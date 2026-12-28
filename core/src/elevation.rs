//! The app runs with normal rights. When something needs an administrator it starts itself a second time
//! with "runas" for that one job, which is when Windows asks. The result comes back as the exit code.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};

use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcessToken, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Owned, PCWSTR, w};

use crate::operation::Action;
use crate::{Error, Result, base64, t, win};

pub const FLAG: &str = "--elevated";
const INVALID_PARAMETER: i32 = 87;

static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// The tests are a program of their own; they name the real one here.
pub fn use_program(path: &Path) {
    let _ = PROGRAM.set(path.to_owned());
}

/// The Everyswitch that is started for the elevated helper and the timer.
pub fn program() -> Result<PathBuf> {
    match PROGRAM.get() {
        Some(path) => Ok(path.clone()),
        None => Ok(std::env::current_exe()?),
    }
}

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
            GetTokenInformation(*token, TokenElevation, Some(target), size, &mut size).is_ok() && elevation.TokenIsElevated != 0
        }
    });
    *ELEVATED
}

/// Has the elevated helper do the actions and waits for it.
pub fn run(actions: &[Action]) -> Result<()> {
    let payload = base64::encode(&serde_json::to_vec(actions)?);
    if payload.len() > 30_000 {
        return Err(Error::new(t!("Too many changes at once")));
    }
    let process = elevate(&format!("{FLAG} {payload}"))?;
    let mut code = 0u32;
    unsafe {
        WaitForSingleObject(*process, INFINITE);
        GetExitCodeProcess(*process, &mut code)?;
    }
    if code == 0 { Ok(()) } else { Err(Error::win32(code as i32)) }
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

/// Body of the elevated helper. The return value is the exit code.
pub fn run_helper(payload: &str) -> i32 {
    let actions: Option<Vec<Action>> = base64::decode(payload).and_then(|json| serde_json::from_slice(&json).ok());
    let Some(actions) = actions else { return INVALID_PARAMETER };
    if actions.is_empty() || !actions.iter().all(|a| a.needs_admin() && a.is_allowed()) {
        return INVALID_PARAMETER;
    }
    win::init_com();
    match actions.iter().try_for_each(Action::apply) {
        Ok(()) => 0,
        Err(error) if error.code == 0 => 1,
        Err(error) => error.code,
    }
}
