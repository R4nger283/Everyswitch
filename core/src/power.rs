//! Shutdown, sleep, the timer and the power plans.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, HANDLE, HLOCAL, LUID, LocalFree};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::{
    ACCESS_SCHEME, IsPwrHibernateAllowed, PowerClearRequest, PowerCreateRequest, PowerEnumerate, PowerGetActiveScheme,
    PowerReadACValueIndex, PowerReadFriendlyName, PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetActiveScheme,
    PowerSetRequest, PowerWriteACValueIndex, SetSuspendState,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcessToken, POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows::core::{GUID, Owned, PWSTR};

use crate::{Error, Result, elevation, processes, storage, t, win};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PowerAction {
    ShutDown,
    Restart,
    Sleep,
    Hibernate,
    Lock,
    SignOut,
}

impl PowerAction {
    const ALL: [(Self, &'static str); 6] = [
        (Self::ShutDown, "shut-down"),
        (Self::Restart, "restart"),
        (Self::Sleep, "sleep"),
        (Self::Hibernate, "hibernate"),
        (Self::Lock, "lock"),
        (Self::SignOut, "sign-out"),
    ];
}

/// Does it right now.
pub fn run(action: PowerAction) -> Result<()> {
    match action {
        PowerAction::ShutDown => shutdown(&["/s", "/t", "0"]),
        PowerAction::Restart => shutdown(&["/r", "/t", "0"]),
        PowerAction::SignOut => shutdown(&["/l"]),
        PowerAction::Sleep => suspend(false),
        PowerAction::Hibernate => suspend(true),
        PowerAction::Lock => Ok(unsafe { LockWorkStation() }?),
    }
}

pub fn can_hibernate() -> bool {
    unsafe { IsPwrHibernateAllowed() }
}

/// Restarts into the BIOS/UEFI screen.
pub fn restart_to_firmware() -> Result<()> {
    shutdown(&["/r", "/fw", "/t", "0"])
}

fn suspend(hibernate: bool) -> Result<()> {
    allow_shutdown()?;
    if unsafe { SetSuspendState(hibernate, false, false) } { Ok(()) } else { Err(Error::last()) }
}

fn shutdown(arguments: &[&str]) -> Result<()> {
    let status = win::hidden(win::system_folder().join("shutdown.exe")).args(arguments).status()?;
    match status.code() {
        Some(0) => Ok(()),
        code => Err(Error::win32(code.unwrap_or(1))),
    }
}

fn allow_shutdown() -> Result<()> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut id = LUID::default();
        LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut id)?;
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        AdjustTokenPrivileges(*token, false, Some(&privileges), 0, None, None)?;
    }
    Ok(())
}

// ---- timer ---------------------------------------------------------------------------------

pub const WAIT_FLAG: &str = "--wait";
const FILE: &str = "schedule.json";
const WEEK: u64 = 7 * 24 * 3600;

/// A scheduled action. It goes on even when the app is closed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Schedule {
    pub action: Option<PowerAction>,
    /// Milliseconds since 1970.
    pub time: i64,
    booted: i64,
    waiter: u32,
    waiter_started: i64,
}

/// When Windows was started, in milliseconds since 1970.
pub fn last_boot() -> i64 {
    win::now_ms() - unsafe { GetTickCount64() } as i64
}

/// The scheduled action, if it is still going to happen.
pub fn scheduled() -> Option<Schedule> {
    let schedule: Schedule = storage::read(FILE);
    let restarted = (schedule.booted - last_boot()).abs() > 120_000;
    let waiting = schedule.waiter == 0 || processes::started(schedule.waiter) == Some(schedule.waiter_started);
    (schedule.action.is_some() && schedule.time > win::now_ms() && !restarted && waiting).then_some(schedule)
}

pub fn schedule(action: PowerAction, seconds: u64) -> Result<Schedule> {
    let seconds = seconds.max(10);
    if seconds > WEEK {
        return Err(Error::new(t!("At most 7 days ahead")));
    }
    cancel()?;
    let mut schedule =
        Schedule { action: Some(action), time: win::now_ms() + seconds as i64 * 1000, booted: last_boot(), ..Default::default() };
    match action {
        // Windows itself counts down to a shutdown, with or without Everyswitch.
        PowerAction::ShutDown => shutdown(&["/s", "/t", &seconds.to_string()])?,
        PowerAction::Restart => shutdown(&["/r", "/t", &seconds.to_string()])?,
        // It has no countdown for the others: a small Everyswitch process waits for the time.
        _ => {
            schedule.waiter = start_waiter(&elevation::program()?, action, schedule.time)?;
            schedule.waiter_started = processes::started(schedule.waiter).unwrap_or_default();
        }
    }
    storage::write(FILE, &schedule)?;
    Ok(schedule)
}

fn start_waiter(program: &Path, action: PowerAction, time: i64) -> Result<u32> {
    let name = PowerAction::ALL.iter().find(|(a, _)| *a == action).map_or("", |(_, name)| name);
    Ok(win::hidden(program).args([WAIT_FLAG, name, &time.to_string()]).spawn()?.id())
}

/// Says whether there was anything to cancel.
pub fn cancel() -> Result<bool> {
    const NOTHING_SCHEDULED: i32 = 1116;
    let Some(schedule) = scheduled() else { return Ok(false) };
    if schedule.waiter != 0 {
        processes::terminate(schedule.waiter, schedule.waiter_started)?;
    } else if let Err(error) = shutdown(&["/a"])
        && error.code != NOTHING_SCHEDULED
    {
        return Err(error);
    }
    storage::write(FILE, &Schedule::default())?;
    Ok(true)
}

/// `--wait sleep 1767000000000`: does that one thing when the time comes. Returns the exit code.
pub fn wait_and_run(action: &str, time: &str) -> i32 {
    let action = PowerAction::ALL.iter().find(|(_, name)| *name == action);
    let (Some((action, _)), Ok(time)) = (action, time.parse::<i64>()) else { return 87 };
    loop {
        let left = time - win::now_ms();
        if left <= 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(left.min(20_000) as u64));
    }
    // If the computer slept through the moment and woke up much later, don't put it to sleep again.
    if win::now_ms() - time > 120_000 {
        return 0;
    }
    run(*action).map_or_else(|error| error.code, |()| 0)
}

// ---- keep awake ----------------------------------------------------------------------------

struct Request(Owned<HANDLE>);
// A power request belongs to the process, not to the thread that made it.
unsafe impl Send for Request {}

static AWAKE: Mutex<Option<Request>> = Mutex::new(None);

pub fn is_kept_awake() -> bool {
    AWAKE.lock().unwrap_or_else(PoisonError::into_inner).is_some()
}

/// Neither the screen nor the computer goes to sleep while the app is open.
pub fn keep_awake(on: bool) -> Result<()> {
    let mut awake = AWAKE.lock().unwrap_or_else(PoisonError::into_inner);
    if on == awake.is_some() {
        return Ok(());
    }
    if let Some(Request(handle)) = awake.take() {
        unsafe {
            PowerClearRequest(*handle, PowerRequestDisplayRequired)?;
            PowerClearRequest(*handle, PowerRequestSystemRequired)?;
        }
        return Ok(());
    }
    let mut reason: Vec<u16> = "Everyswitch\0".encode_utf16().collect();
    let context = REASON_CONTEXT {
        Version: 0,
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(reason.as_mut_ptr()) },
    };
    unsafe {
        let handle = Owned::new(PowerCreateRequest(&context)?);
        PowerSetRequest(*handle, PowerRequestDisplayRequired)?;
        PowerSetRequest(*handle, PowerRequestSystemRequired)?;
        *awake = Some(Request(handle));
    }
    Ok(())
}

// ---- power plans ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub active: bool,
}

pub fn plans() -> Result<Vec<Plan>> {
    let active = active_plan()?;
    let mut plans = Vec::new();
    loop {
        let mut plan = GUID::zeroed();
        let mut size = size_of::<GUID>() as u32;
        let target = Some((&raw mut plan).cast::<u8>());
        let status = unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, plans.len() as u32, target, &mut size) };
        if status == ERROR_NO_MORE_ITEMS {
            return Ok(plans);
        }
        win::check(status)?;
        let id = win::guid_text(&plan);
        plans.push(Plan { name: plan_name(&id), active: id == active, id });
    }
}

pub fn plan_name(id: &str) -> String {
    match id {
        "381b4222-f694-41f0-9685-ff5bb260df2e" => return t!("Balanced"),
        "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c" => return t!("High performance"),
        "a1841308-3541-4fab-bc81-f71556f20b4a" => return t!("Power saver"),
        "e9a42b02-d5df-448d-aa00-03f14749eb61" => return t!("Ultimate performance"),
        _ => {}
    }
    let mut buffer = [0u16; 256];
    let mut size = size_of_val(&buffer) as u32;
    let guid = win::guid(id).unwrap_or_default();
    let status = unsafe { PowerReadFriendlyName(None, Some(&guid), None, None, Some(buffer.as_mut_ptr().cast()), &mut size) };
    match win::text(&buffer).as_str() {
        "" => t!("Unnamed plan"),
        _ if status.is_err() => t!("Unnamed plan"),
        "Ultimate Performance" => t!("Ultimate performance"),
        name => name.to_owned(),
    }
}

pub fn active_plan() -> Result<String> {
    active_plan_guid().map(|plan| win::guid_text(&plan))
}

fn active_plan_guid() -> Result<GUID> {
    let mut plan: *mut GUID = std::ptr::null_mut();
    unsafe {
        win::check(PowerGetActiveScheme(None, &mut plan))?;
        let id = *plan;
        LocalFree(Some(HLOCAL(plan.cast())));
        Ok(id)
    }
}

pub fn select_plan(id: &str) -> Result<()> {
    let plan = win::guid(id).ok_or_else(|| Error::win32(87))?;
    win::check(unsafe { PowerSetActiveScheme(None, Some(&plan)) })
}

const DISPLAY: (GUID, GUID) =
    (GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99), GUID::from_u128(0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e));
const SLEEP: (GUID, GUID) =
    (GUID::from_u128(0x238c9fa8_0aad_41ed_83f4_97be242c8f20), GUID::from_u128(0x29f6c1db_86da_48c5_9fdb_f2b67b1f44da));

/// Minutes until the display turns off or the computer sleeps, on mains power. 0 = never.
pub fn timeout(display: bool) -> Result<u32> {
    let (group, setting) = if display { DISPLAY } else { SLEEP };
    let mut seconds = 0u32;
    let plan = active_plan_guid()?;
    win::check(unsafe { PowerReadACValueIndex(None, Some(&plan), Some(&group), Some(&setting), &mut seconds) })?;
    Ok(seconds / 60)
}

pub fn set_timeout(display: bool, minutes: u32) -> Result<()> {
    let (group, setting) = if display { DISPLAY } else { SLEEP };
    let plan = active_plan_guid()?;
    unsafe {
        win::check(PowerWriteACValueIndex(None, &plan, Some(&group), Some(&setting), minutes * 60))?;
        // Selecting the plan again makes the value count at once.
        win::check(PowerSetActiveScheme(None, Some(&plan)))
    }
}
