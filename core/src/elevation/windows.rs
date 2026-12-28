//! The helper is started with "runas", which is when Windows asks. Its result comes back as the exit code.

use std::ffi::c_void;
use std::sync::LazyLock;

use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Owned, PCWSTR, w};

use super::{FLAG, program};
use crate::{Error, Result, t, win};

pub fn is_elevated() -> bool {
    static ELEVATED: LazyLock<bool> = LazyLock::new(|| {
        let mut token = HANDLE::default();
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = size_of::<TOKEN_ELEVATION>() as u32;
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
                return false;
            }
            let token = Owned::new(token);
            let target: *mut c_void = (&raw mut elevation).cast();
            GetTokenInformation(*token, TokenElevation, Some(target), size, &mut size).is_ok()
                && elevation.TokenIsElevated != 0
        }
    });
    *ELEVATED
}

pub fn start_helper(payload: &str) -> Result<()> {
    if payload.len() > 30_000 {
        return Err(Error::new(t!("Too many changes at once")));
    }
    let process = elevate(&format!("{FLAG} {payload}"))?;
    let mut code = 0u32;
    unsafe {
        WaitForSingleObject(*process, INFINITE);
        GetExitCodeProcess(*process, &mut code)?;
    }
    if code == 0 { Ok(()) } else { Err(Error::system(code as i32)) }
}

/// Reopens the whole app as administrator on the given page. This one should close right after.
pub fn reopen_elevated(page: &str) -> Result<()> {
    let page: String = page.chars().filter(char::is_ascii_alphanumeric).collect();
    elevate(&format!("--takeover {} --page {page}", std::process::id())).map(drop)
}

fn elevate(arguments: &str) -> Result<Owned<HANDLE>> {
    let program = HSTRING::from(program()?.as_path());
    let arguments = HSTRING::from(arguments);
    win::on_shell_thread(|| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            hwnd: win::main_window(),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(arguments.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        match unsafe { ShellExecuteExW(&mut info) } {
            Ok(()) if !info.hProcess.is_invalid() => Ok(info.hProcess.0 as isize),
            Ok(()) => Err(Error::new(t!("The administrator helper could not be started"))),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => {
                Err(Error::cancelled(t!("Administrator approval was not given; nothing changed")))
            }
            Err(e) => Err(e.into()),
        }
    })
    .map(|handle| unsafe { Owned::new(HANDLE(handle as *mut c_void)) })
}

/// The scheduled tasks, the firewall and others are COM objects.
pub fn prepare() {
    win::init_com();
}

/// Turns the result of the helper into its exit code.
pub fn report(result: Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) if error.code == 0 => 1,
        Err(error) => error.code,
    }
}
