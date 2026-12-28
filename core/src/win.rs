//! Small helpers around the Windows API.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Once;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{FILETIME, HWND, WIN32_ERROR};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFilesX86, FOLDERID_System, FOLDERID_Windows, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::{GUID, HSTRING, PWSTR};

use crate::registry::{Key, Root};
use crate::{Error, Result};

/// The text in a fixed buffer, up to the closing zero.
pub fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// Copies a text that belongs to Windows.
///
/// # Safety
/// `text` is null or points to a text that ends with a zero.
pub unsafe fn copy(text: PWSTR) -> String {
    if text.is_null() { String::new() } else { String::from_utf16_lossy(text.as_wide()) }
}

/// Takes over a text that Windows allocated for us.
///
/// # Safety
/// `text` is null or was allocated with `CoTaskMemAlloc` and is not used afterwards.
pub unsafe fn take(text: PWSTR) -> String {
    let copied = copy(text);
    if !text.is_null() {
        CoTaskMemFree(Some(text.0 as *const _));
    }
    copied
}

pub fn check(code: WIN32_ERROR) -> Result<()> {
    if code.0 == 0 { Ok(()) } else { Err(Error::system(code.0 as i32)) }
}

pub fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// Milliseconds since 1970 from the 100-nanosecond ticks since 1601 that Windows uses.
pub fn unix_ms(ticks: u64) -> i64 {
    (ticks / 10_000) as i64 - 11_644_473_600_000
}

pub fn ticks_from_unix_ms(ms: i64) -> u64 {
    ((ms + 11_644_473_600_000).max(0) as u64) * 10_000
}

/// One of the folders Windows knows by an id, or an empty path if this computer has none.
pub fn folder(id: &GUID) -> PathBuf {
    match unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) } {
        Ok(path) => PathBuf::from(unsafe { take(path) }),
        Err(_) => PathBuf::new(),
    }
}

pub fn windows_folder() -> PathBuf {
    folder(&FOLDERID_Windows)
}

pub fn system_folder() -> PathBuf {
    folder(&FOLDERID_System)
}

/// Windows 11 and not 10, which calls itself 10 as well.
pub fn is_11() -> bool {
    const FIRST: u32 = 22_000;
    let version = Key::open(Root::Machine, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    version.and_then(|key| key.text("CurrentBuildNumber")?.parse::<u32>().ok()).is_some_and(|build| build >= FIRST)
}

pub fn has_edge() -> bool {
    folder(&FOLDERID_ProgramFilesX86).join(r"Microsoft\Edge\Application\msedge.exe").is_file()
}

/// Fills in `%NAMES%`.
pub fn expand(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let source = HSTRING::from(text);
    unsafe {
        let mut buffer = vec![0u16; ExpandEnvironmentStringsW(&source, None) as usize + 1];
        if ExpandEnvironmentStringsW(&source, Some(&mut buffer)) == 0 { text.to_owned() } else { self::text(&buffer) }
    }
}

/// Makes COM usable on every thread of this process.
pub fn init_com() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
}

/// The shell expects a thread of its own kind: this runs `work` on one and waits for it.
pub fn on_shell_thread<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let thread = scope.spawn(|| {
            let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
            let result = work();
            if ready {
                unsafe { CoUninitialize() };
            }
            result
        });
        thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// A console program without the black window.
pub fn hidden(program: impl AsRef<std::ffi::OsStr>) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Memory for the structures that Windows writes one after another, aligned for all of them.
pub struct Buffer(Vec<u64>);

impl Buffer {
    pub fn new(bytes: usize) -> Self {
        Self(vec![0; bytes.div_ceil(8)])
    }

    pub fn len(&self) -> u32 {
        (self.0.len() * 8) as u32
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.0.len() * 8) }
    }

    pub fn ptr<T>(&mut self) -> *mut T {
        self.0.as_mut_ptr().cast()
    }
}

/// Reads a GUID, with or without the braces.
pub fn guid(text: &str) -> Option<GUID> {
    let digits: String = text.trim_start_matches('{').trim_end_matches('}').split('-').collect();
    if digits.len() != 32 { None } else { u128::from_str_radix(&digits, 16).ok().map(GUID::from_u128) }
}

pub fn guid_text(guid: &GUID) -> String {
    format!("{guid:?}").to_lowercase()
}

static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Questions that Windows asks appear in front of this window.
pub fn set_main_window(handle: isize) {
    MAIN_WINDOW.store(handle, Ordering::Relaxed);
}

pub fn main_window() -> HWND {
    HWND(MAIN_WINDOW.load(Ordering::Relaxed) as *mut _)
}
