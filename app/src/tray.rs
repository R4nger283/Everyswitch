//! The icon in the tray, next to the clock.

use everyswitch_core::{Result, audio, t};
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Wry};

use crate::window;

const ID: &str = "tray";

pub fn set(app: &AppHandle, on: bool) -> Result<()> {
    // Also when it is there already: the language of its menu may have changed.
    app.remove_tray_by_id(ID);
    if on && is_offered() { build(app).map(drop).map_err(window::error) } else { Ok(()) }
}

/// Whether this desktop shows such icons. GNOME needs an extension for it, which Ubuntu has.
#[cfg(target_os = "linux")]
pub fn is_offered() -> bool {
    everyswitch_core::linux::has_tray()
}

#[cfg(windows)]
pub fn is_offered() -> bool {
    true
}

/// Whether closing the window leaves something to click on.
pub fn is_there(app: &AppHandle) -> bool {
    app.tray_by_id(ID).is_some()
}

fn build(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let item = |id: &str, text: String| MenuItem::with_id(app, id, text, true, None::<&str>);
    let menu = Menu::with_items(
        app,
        &[
            &item("open", t!("Open Everyswitch"))?,
            &item("mute", t!("Mute or unmute"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("quit", t!("Quit"))?,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id(ID)
        .tooltip("Everyswitch")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(chosen)
        .on_tray_icon_event(clicked);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)
}

fn chosen(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "open" => window::show(app, false),
        "mute" => {
            let master = audio::read().ok().and_then(|state| state.faders.into_iter().find(|f| f.id == audio::MASTER));
            if let Some(master) = master {
                let _ = audio::set_muted(audio::MASTER, !master.muted);
            }
        }
        _ => app.exit(0),
    }
}

fn clicked(tray: &TrayIcon<Wry>, event: TrayIconEvent) {
    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
        window::show(tray.app_handle(), false);
    }
}
