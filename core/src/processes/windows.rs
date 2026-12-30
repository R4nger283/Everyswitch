//! The list comes from a single call of the Windows kernel that touches none of the processes.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::{
    ERROR_INVALID_PARAMETER, FILETIME, HANDLE, NTSTATUS, RtlNtStatusToDosError, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, ALL_PROCESSOR_GROUPS, BELOW_NORMAL_PRIORITY_CLASS, GetActiveProcessorCount,
    GetPriorityClass, GetProcessTimes, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, IsProcessCritical, NORMAL_PRIORITY_CLASS,
    OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    SetPriorityClass, TerminateProcess, WaitForSingleObject,
};
use windows::core::{BOOL, Owned, PWSTR};

use super::{Priority, Process, file_id};
use crate::{Error, Result, files, t, win};

// Freezing whole processes is not in the documented API; Process Explorer uses the same two calls.
windows_core::link!("ntdll.dll" "system" fn NtSuspendProcess(process: HANDLE) -> NTSTATUS);

windows_core::link!("ntdll.dll" "system" fn NtResumeProcess(process: HANDLE) -> NTSTATUS);

/// Ending one of these means a blue screen or losing the session.
const UNTOUCHABLE: [&str; 19] = [
    "system",
    "secure system",
    "registry",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "svchost.exe",
    "vmmem",
    "vmmemwsl",
    "idle",
    "system idle process",
    "ntoskrnl.exe",
];

/// `SYSTEM_PROCESS_INFORMATION`, followed by its threads.
#[repr(C)]
struct RawProcess {
    next: u32,
    threads: u32,
    private_memory: i64,
    hard_faults: u32,
    most_threads: u32,
    cycles: u64,
    created: i64,
    user_time: i64,
    kernel_time: i64,
    name: UNICODE_STRING,
    base_priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    key: usize,
    memory: [usize; 12],
    operations: [i64; 3],
    read: i64,
    written: i64,
    other: i64,
}

const _: () = assert!(size_of::<RawProcess>() == 256);

/// `SYSTEM_THREAD_INFORMATION`
#[repr(C)]
struct RawThread {
    times: [i64; 3],
    wait_time: u32,
    start: usize,
    ids: [usize; 2],
    priority: i32,
    base_priority: i32,
    switches: u32,
    state: u32,
    wait_reason: u32,
}

const _: () = assert!(size_of::<RawThread>() == 80);

type ProcessId = (u32, i64);

#[derive(Default)]
struct Sampler {
    /// Processor time and disk bytes of the last look.
    before: HashMap<ProcessId, (i64, i64)>,
    looked: Option<Instant>,
    paths: HashMap<ProcessId, Option<String>>,
}

static SAMPLER: LazyLock<Mutex<Sampler>> = LazyLock::new(Mutex::default);

/// Of the whole machine: this process may be limited to a few of them.
static PROCESSORS: LazyLock<f64> =
    LazyLock::new(|| f64::from(unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.max(1)));

/// All processes. Processor and disk use are measured since the last call.
pub fn list() -> Result<Vec<Process>> {
    let mut sampler = SAMPLER.lock().unwrap_or_else(PoisonError::into_inner);
    let mut buffer = raw_list()?;
    let now = Instant::now();
    let seconds = sampler.looked.map_or(0.0, |before| (now - before).as_secs_f64());
    let mut processes = Vec::with_capacity(320);
    let mut fresh = HashMap::with_capacity(320);
    let mut at = buffer.ptr::<u8>().cast_const();
    loop {
        // Windows fills the buffer with one structure after another; `next` leads to the following one.
        let raw = unsafe { &*at.cast::<RawProcess>() };
        if raw.pid != 0 {
            let id = (raw.pid as u32, raw.created);
            let (busy, bytes) = (raw.user_time + raw.kernel_time, raw.read + raw.written);
            let (cpu, disk) = match sampler.before.get(&id) {
                Some(before) if seconds > 0.05 => (
                    ((busy - before.0) as f64 / 1e7 / seconds / *PROCESSORS * 100.0).clamp(0.0, 100.0),
                    ((bytes - before.1) as f64 / seconds).max(0.0),
                ),
                _ => (0.0, 0.0),
            };
            fresh.insert(id, (busy, bytes));
            let name = unsafe { name_of(raw) };
            processes.push(Process {
                pid: id.0,
                parent: raw.parent as u32,
                session: raw.session,
                path: sampler.paths.entry(id).or_insert_with(|| path_of(id.0)).clone(),
                started: if raw.created > 0 { win::unix_ms(raw.created as u64) } else { 0 },
                memory: raw.private_memory.max(0) as u64,
                cpu,
                disk,
                suspended: unsafe { is_suspended(raw) },
                critical: is_untouchable(&name),
                name,
            });
        }
        if raw.next == 0 {
            break;
        }
        at = unsafe { at.add(raw.next as usize) };
    }
    sampler.paths.retain(|id, _| fresh.contains_key(id));
    sampler.before = fresh;
    sampler.looked = Some(now);
    Ok(processes)
}

/// The files of everything that runs, by their ids. Cheap enough to ask every few seconds.
pub fn names() -> HashSet<String> {
    let mut names = HashSet::with_capacity(160);
    let Ok(mut buffer) = raw_list() else { return names };
    let mut at = buffer.ptr::<u8>().cast_const();
    loop {
        let raw = unsafe { &*at.cast::<RawProcess>() };
        names.insert(file_id(&unsafe { name_of(raw) }));
        if raw.next == 0 {
            return names;
        }
        at = unsafe { at.add(raw.next as usize) };
    }
}

fn raw_list() -> Result<win::Buffer> {
    let mut size = 1usize << 20;
    loop {
        let mut buffer = win::Buffer::new(size);
        let mut needed = 0u32;
        let target = buffer.ptr::<c_void>();
        match unsafe { NtQuerySystemInformation(SystemProcessInformation, target, buffer.len(), &mut needed) } {
            status if status.is_ok() => return Ok(buffer),
            STATUS_INFO_LENGTH_MISMATCH => size = (size * 2).max(needed as usize + (1 << 16)),
            _ => return Err(Error::new(t!("Could not read the list of processes"))),
        }
    }
}

unsafe fn name_of(raw: &RawProcess) -> String {
    if raw.name.Buffer.is_null() || raw.name.Length == 0 {
        return "System".to_owned();
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(raw.name.Buffer.0, raw.name.Length as usize / 2))
}

unsafe fn is_suspended(raw: &RawProcess) -> bool {
    const WAITING: u32 = 5;
    const SUSPENDED: [u32; 2] = [5, 12];
    let first = std::ptr::from_ref(raw).add(1).cast::<RawThread>();
    let threads = std::slice::from_raw_parts(first, raw.threads as usize);
    !threads.is_empty() && threads.iter().all(|t| t.state == WAITING && SUSPENDED.contains(&t.wait_reason))
}

fn is_untouchable(name: &str) -> bool {
    UNTOUCHABLE.contains(&name.to_lowercase().as_str())
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<Owned<HANDLE>> {
    unsafe { OpenProcess(access, false, pid).map(|handle| Owned::new(handle)) }
}

pub fn path_of(pid: u32) -> Option<String> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let target = PWSTR(buffer.as_mut_ptr());
    unsafe { QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, target, &mut length) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// When the process was started, in milliseconds since 1970. `None` if there is no such process.
pub fn started(pid: u32) -> Option<i64> {
    started_of(*open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?)
}

fn started_of(process: HANDLE) -> Option<i64> {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    // A process that has ended stays known as long as somebody holds a handle to it.
    (win::ticks(exited) == 0).then(|| win::unix_ms(win::ticks(created)))
}

/// Waits until a process has ended, but not longer than this.
pub fn wait_for_end(pid: u32, longest: Duration) {
    if let Ok(process) = open(pid, PROCESS_SYNCHRONIZE) {
        unsafe { WaitForSingleObject(*process, longest.as_millis() as u32) };
    }
}

/// In the folder of Windows, or too well protected to tell where it is.
pub fn belongs_to_the_system(process: &Process) -> bool {
    static FOLDER: LazyLock<String> = LazyLock::new(|| win::windows_folder().to_string_lossy().to_lowercase() + "\\");
    process.critical || process.path.as_ref().is_none_or(|path| path.to_lowercase().starts_with(&*FOLDER))
}

fn is_critical(pid: u32) -> bool {
    let Ok(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    let mut critical = BOOL::default();
    unsafe { IsProcessCritical(*process, &mut critical) }.is_ok() && critical.as_bool()
}

/// Ends a process. Fine if it is gone already.
pub fn terminate(pid: u32, started: i64) -> Result<()> {
    let name = path_of(pid).map(|path| files::stem(&path) + ".exe").unwrap_or_default();
    if is_untouchable(&name) || is_critical(pid) {
        return Err(Error::new(t!("Your system needs this; ending it would crash the computer or sign you out")));
    }
    let process = match open(pid, PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) {
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(()),
        process => process?,
    };
    // The pid may belong to another program by now.
    if started_of(*process).is_none_or(|now| (now - started).abs() > 1000) {
        return Ok(());
    }
    unsafe {
        TerminateProcess(*process, 1)?;
        WaitForSingleObject(*process, 3000);
    }
    Ok(())
}

/// A frozen program stays in memory but uses no processor time.
pub fn set_suspended(pid: u32, suspend: bool) -> Result<()> {
    if pid == std::process::id() {
        return Err(Error::new(t!("Everyswitch cannot freeze itself")));
    }
    if suspend && (is_critical(pid) || path_of(pid).is_some_and(|p| is_untouchable(&(files::stem(&p) + ".exe")))) {
        return Err(Error::new(t!("Your system needs this and it cannot be frozen")));
    }
    let process = open(pid, PROCESS_SUSPEND_RESUME)?;
    let status = unsafe { if suspend { NtSuspendProcess(*process) } else { NtResumeProcess(*process) } };
    if status.is_ok() { Ok(()) } else { Err(Error::system(unsafe { RtlNtStatusToDosError(status) } as i32)) }
}

impl Priority {
    const ALL: [(Self, PROCESS_CREATION_FLAGS); 5] = [
        (Self::Low, IDLE_PRIORITY_CLASS),
        (Self::BelowNormal, BELOW_NORMAL_PRIORITY_CLASS),
        (Self::Normal, NORMAL_PRIORITY_CLASS),
        (Self::AboveNormal, ABOVE_NORMAL_PRIORITY_CLASS),
        (Self::High, HIGH_PRIORITY_CLASS),
    ];
}

pub fn priority(pid: u32) -> Option<Priority> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let class = unsafe { GetPriorityClass(*process) };
    Priority::ALL.iter().find(|(_, flag)| flag.0 == class).map(|(priority, _)| *priority)
}

pub fn set_priority(pid: u32, priority: Priority) -> Result<()> {
    let process = open(pid, PROCESS_SET_INFORMATION)?;
    let class = Priority::ALL.iter().find(|(p, _)| *p == priority).map_or(NORMAL_PRIORITY_CLASS, |(_, flag)| *flag);
    Ok(unsafe { SetPriorityClass(*process, class) }?)
}

/// Helps when the taskbar is stuck: ends Explorer, Windows starts a new one.
pub fn restart_explorer() -> Result<()> {
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session)? };
    let explorers = || -> Result<Vec<Process>> {
        let is_explorer = |p: &Process| p.session == session && p.name.eq_ignore_ascii_case("explorer.exe");
        Ok(list()?.into_iter().filter(is_explorer).collect())
    };
    for explorer in explorers()? {
        terminate(explorer.pid, explorer.started)?;
    }
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(250));
        if !explorers()?.is_empty() {
            return Ok(());
        }
    }
    files::execute(&win::windows_folder().join("explorer.exe").to_string_lossy(), "", "")
}
