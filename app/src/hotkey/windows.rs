//! Windows tells the thread that has asked for the keys.

use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use everyswitch_core::shortcuts::Keys;
use everyswitch_core::{Error, Result};
use tauri::AppHandle;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

/// The thread that listens. A hotkey belongs to the thread that asked for it.
static LISTENER: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);

pub fn is_offered() -> bool {
    true
}

/// Listens to these keys and to no others. Answers with those that another program has.
pub fn listen(app: &AppHandle, wanted: Vec<Keys>) -> Result<Vec<Keys>> {
    let mut listener = LISTENER.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((thread, handle)) = listener.take() {
        unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) }?;
        // Windows takes the keys back when the thread has ended.
        let _ = handle.join();
    }
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let (ready, answer) = mpsc::channel();
    let app = app.clone();
    let handle = std::thread::spawn(move || unsafe {
        let mut message = MSG::default();
        // Only a thread that has looked for messages once can get any.
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let is_refused =
            |(id, keys): &(i32, &Keys)| RegisterHotKey(None, *id, modifiers(keys), u32::from(keys.key.code)).is_err();
        let refused = (1..).zip(&wanted).filter(is_refused).map(|(_, keys)| keys.clone()).collect::<Vec<_>>();
        let _ = ready.send((GetCurrentThreadId(), refused));
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_HOTKEY
                && let Some(keys) = wanted.get(message.wParam.0.wrapping_sub(1))
            {
                super::pressed(&app, keys);
            }
        }
    });
    let (thread, refused) = answer.recv().map_err(|_| Error::unknown())?;
    *listener = Some((thread, handle));
    Ok(refused)
}

fn modifiers(keys: &Keys) -> HOT_KEY_MODIFIERS {
    let held = [(keys.control, MOD_CONTROL), (keys.alt, MOD_ALT), (keys.shift, MOD_SHIFT), (keys.system, MOD_WIN)];
    held.into_iter().filter(|(held, _)| *held).fold(MOD_NOREPEAT, |all, (_, modifier)| all | modifier)
}
