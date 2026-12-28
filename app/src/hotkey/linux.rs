//! The desktop keeps the keys where it can.

use everyswitch_core::Result;
use everyswitch_core::linux::keys;
use tauri::AppHandle;

use crate::window;

pub fn is_offered() -> bool {
    keys::are_offered()
}

pub fn set(app: &AppHandle, on: bool) -> Result<()> {
    let app = app.clone();
    keys::set(on, window::BOX_FLAG, move || window::show(&app, true))
}
