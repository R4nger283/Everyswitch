//! Everyswitch's own settings.

use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::lang::Language;
use crate::{Result, storage};

const FILE: &str = "settings.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    /// Like the rest of the desktop.
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: Theme,
    /// `None` until chosen: then the language of the system counts.
    pub language: Option<Language>,
    /// Closing the window leaves the app next to the clock.
    pub stay_in_tray: bool,
    /// Ctrl + Alt + K opens the window from anywhere.
    pub hotkey: bool,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
    pub page: String,
    /// Saved command lines.
    pub commands: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            language: None,
            stay_in_tray: false,
            hotkey: false,
            width: 1160.0,
            height: 760.0,
            maximized: false,
            page: "desk".to_owned(),
            commands: Vec::new(),
        }
    }
}

static CURRENT: LazyLock<Mutex<Settings>> = LazyLock::new(|| Mutex::new(storage::read(FILE)));

fn lock() -> MutexGuard<'static, Settings> {
    CURRENT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn current() -> Settings {
    lock().clone()
}

/// Changes the settings and writes them down.
pub fn change(change: impl FnOnce(&mut Settings)) -> Result<Settings> {
    let mut settings = lock();
    let before = settings.clone();
    change(&mut settings);
    if *settings != before {
        storage::write(FILE, &*settings)?;
    }
    Ok(settings.clone())
}
