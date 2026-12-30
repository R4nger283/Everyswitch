//! The desktop keeps the keys where it can.

use everyswitch_core::linux::keys::{self, Wanted};
use everyswitch_core::shortcuts::{self, Keys};
use everyswitch_core::{Result, settings, t};
use tauri::AppHandle;

use crate::window;

pub fn is_offered() -> bool {
    keys::are_offered()
}

/// Listens to these keys and to no others. Answers with those that another program has.
pub fn listen(app: &AppHandle, wanted: Vec<Keys>) -> Result<Vec<Keys>> {
    let own = settings::current().shortcuts;
    let describe = |keys: Keys| match own.iter().find(|shortcut| shortcut.keys == keys) {
        Some(shortcut) => {
            Wanted { id: keys.id(), title: shortcut.does.title(), arguments: format!("{} {keys}", shortcuts::FLAG), keys }
        }
        None => Wanted {
            id: keys::BOX.to_owned(),
            title: t!("Open the command box"),
            arguments: window::BOX_FLAG.to_owned(),
            keys,
        },
    };
    let app = app.clone();
    keys::listen(wanted.into_iter().map(describe).collect(), move |keys| super::pressed(&app, keys))
}
