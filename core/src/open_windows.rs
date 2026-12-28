//! The windows that show up on the taskbar.

use std::ffi::c_void;

use serde::Serialize;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible, PostMessageW, SW_MINIMIZE, SW_RESTORE, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindowAsync, WM_CLOSE, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{BOOL, HSTRING, w};

use crate::{Result, processes, win};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub handle: isize,
    pub pid: u32,
    pub title: String,
    pub path: Option<String>,
    pub minimized: bool,
    pub topmost: bool,
}

pub fn list() -> Vec<Window> {
    unsafe extern "system" fn visit(window: HWND, list: LPARAM) -> BOOL {
        let list = &mut *(list.0 as *mut Vec<Window>);
        list.extend(read(window));
        true.into()
    }
    let mut windows: Vec<Window> = Vec::new();
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut windows as isize)) };
    windows
}

unsafe fn read(window: HWND) -> Option<Window> {
    if !IsWindowVisible(window).as_bool() {
        return None;
    }
    let style = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
    let has = |flag: u32| style & flag != 0;
    let owned = GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
    if has(WS_EX_TOOLWINDOW.0) || (owned && !has(WS_EX_APPWINDOW.0)) {
        return None;
    }
    let length = GetWindowTextLengthW(window);
    if length == 0 || is_cloaked(window) {
        return None;
    }
    let mut title = vec![0u16; length as usize + 1];
    GetWindowTextW(window, &mut title);
    let title = win::text(&title);
    let pid = owner(window, &title);
    Some(Window {
        handle: window.0 as isize,
        pid,
        title,
        path: processes::path_of(pid),
        minimized: IsIconic(window).as_bool(),
        topmost: has(WS_EX_TOPMOST.0),
    })
}

/// The process that a window is about. What looks like the window of a Store app is a frame that belongs to Windows;
/// the app has its own window inside. While it sleeps, that one is kept outside the frame, under the same title.
unsafe fn owner(window: HWND, title: &str) -> u32 {
    let pid_of = |window: HWND| {
        let mut pid = 0u32;
        GetWindowThreadProcessId(window, Some(&mut pid));
        pid
    };
    let mut class = [0u16; 64];
    GetClassNameW(window, &mut class);
    if win::text(&class) != "ApplicationFrameWindow" {
        return pid_of(window);
    }
    let app = w!("Windows.UI.Core.CoreWindow");
    let inside = FindWindowExW(Some(window), None, app, None);
    inside.or_else(|_| FindWindowExW(None, None, app, &HSTRING::from(title))).map_or_else(|_| pid_of(window), pid_of)
}

/// Windows hides some of its own windows this way, such as sleeping Store apps.
unsafe fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let target: *mut c_void = (&raw mut cloaked).cast();
    DwmGetWindowAttribute(window, DWMWA_CLOAKED, target, size_of::<u32>() as u32).is_ok() && cloaked != 0
}

fn hwnd(handle: isize) -> HWND {
    HWND(handle as *mut c_void)
}

pub fn bring_to_front(handle: isize) {
    unsafe {
        if IsIconic(hwnd(handle)).as_bool() {
            let _ = ShowWindowAsync(hwnd(handle), SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd(handle));
    }
}

pub fn minimize(handle: isize) {
    let _ = unsafe { ShowWindowAsync(hwnd(handle), SW_MINIMIZE) };
}

/// Asks the window to close; it may still want to save something.
pub fn close(handle: isize) -> Result<()> {
    Ok(unsafe { PostMessageW(Some(hwnd(handle)), WM_CLOSE, WPARAM(0), LPARAM(0)) }?)
}

pub fn set_topmost(handle: isize, topmost: bool) -> Result<()> {
    let place = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    Ok(unsafe { SetWindowPos(hwnd(handle), Some(place), 0, 0, 0, 0, flags) }?)
}
