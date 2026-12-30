//! Keys that work from anywhere: Ctrl + Alt + K for the command box, and the shortcuts of the user.

#[cfg_attr(windows, path = "hotkey/windows.rs")]
#[cfg_attr(target_os = "linux", path = "hotkey/linux.rs")]
mod system;

use std::sync::{Mutex, PoisonError};

use everyswitch_core::shortcuts::{self, Keys};
use everyswitch_core::{Error, Result, settings, t};
use tauri::AppHandle;

use crate::window;

pub use system::is_offered;

/// Those that belong to another program.
static REFUSED: Mutex<Vec<Keys>> = Mutex::new(Vec::new());

/// Listens to the keys that stand in the settings now, and no longer to any others.
pub fn follow_settings(app: &AppHandle) -> Result<()> {
    let settings = settings::current();
    let of_the_box = settings.hotkey.then(|| shortcuts::BOX.parse().ok()).flatten();
    let wanted: Vec<Keys> =
        of_the_box.into_iter().chain(settings.shortcuts.into_iter().map(|shortcut| shortcut.keys)).collect();
    let refused = system::listen(app, wanted)?;
    *REFUSED.lock().unwrap_or_else(PoisonError::into_inner) = refused;
    Ok(())
}

pub fn works(keys: &Keys) -> bool {
    !REFUSED.lock().unwrap_or_else(PoisonError::into_inner).contains(keys)
}

/// After a change: an error when just these keys can't be had.
pub fn check(keys: &Keys) -> Result<()> {
    if works(keys) { Ok(()) } else { Err(Error::new(t!("{0} already belongs to another program", keys))) }
}

fn pressed(app: &AppHandle, keys: &Keys) {
    if keys.to_string() == shortcuts::BOX && settings::current().hotkey {
        return window::show(app, true);
    }
    // It may take a while, and more keys may come meanwhile.
    let keys = keys.clone();
    std::thread::spawn(move || shortcuts::press(&keys));
}
