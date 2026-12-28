//! Windows tells the thread that has asked for the keys.

use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};

use everyswitch_core::{Error, Result, t};
use tauri::AppHandle;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, VK_K};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT};

use crate::window;

/// The thread that listens. A hotkey belongs to the thread that asked for it.
static LISTENER: Mutex<Option<u32>> = Mutex::new(None);

pub fn is_offered() -> bool {
    true
}

pub fn set(app: &AppHandle, on: bool) -> Result<()> {
    let mut listener = LISTENER.lock().unwrap_or_else(PoisonError::into_inner);
    if on == listener.is_some() {
        return Ok(());
    }
    if let Some(thread) = listener.take() {
        return Ok(unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }?);
    }
    let (ready, answer) = mpsc::channel();
    let app = app.clone();
    std::thread::spawn(move || unsafe {
        let keys = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
        let result = RegisterHotKey(None, 1, keys, u32::from(VK_K.0)).map(|()| GetCurrentThreadId());
        let worked = result.is_ok();
        let _ = ready.send(result);
        let mut message = MSG::default();
        // Ends with WM_QUIT; Windows then takes the hotkey back by itself.
        while worked && GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_HOTKEY {
                window::show(&app, true);
            }
        }
    });
    let taken = || Error::new(t!("Ctrl + Alt + K already belongs to another program"));
    *listener = Some(answer.recv().map_err(|_| taken())?.map_err(|_| taken())?);
    Ok(())
}
