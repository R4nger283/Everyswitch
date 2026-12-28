//! Monitors, resolutions and the brightness of the monitor itself.

#[cfg_attr(windows, path = "display/windows.rs")]
#[cfg_attr(target_os = "linux", path = "display/linux.rs")]
mod system;

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Sender};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Result;

pub use system::{current_mode, monitors, restore, saved_mode, set_mode, turn_off};

use system::{read_controls, write_controls};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    /// The name the system uses, like `\\.\DISPLAY1` or `HDMI-1`.
    pub device: String,
    pub name: String,
    pub main: bool,
    pub current: Mode,
    /// Largest first.
    pub modes: Vec<Mode>,
    /// The desktop asks by itself whether a new mode looks right, and takes it back without an answer.
    pub asks_itself: bool,
}

/// Counts the trials, so that an old one doesn't end a new one.
static TRIAL: Mutex<u64> = Mutex::new(0);

/// Shows a mode for a moment. Without [`keep_trial`] the old one comes back by itself, because with a picture that
/// can't be seen nobody finds the button for it.
pub fn try_mode(device: &str, mode: Mode, time: Duration) -> Result<()> {
    set_mode(device, mode, false)?;
    let number = next_trial();
    let device = device.to_owned();
    std::thread::spawn(move || {
        std::thread::sleep(time);
        if *TRIAL.lock().unwrap_or_else(PoisonError::into_inner) == number {
            restore(&device);
        }
    });
    Ok(())
}

/// The mode that is being tried out stays until something else changes it.
pub fn keep_trial() {
    next_trial();
}

fn next_trial() -> u64 {
    let mut trial = TRIAL.lock().unwrap_or_else(PoisonError::into_inner);
    *trial += 1;
    *trial
}

// ---- the monitor's own settings ------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Control {
    Brightness,
    Contrast,
}

/// In percent. `None` where the monitor doesn't support it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Controls {
    pub device: String,
    pub brightness: Option<u32>,
    pub contrast: Option<u32>,
}

/// `None` as the device means all monitors.
type Setting = (Option<String>, Control);

enum Job {
    Read(Sender<Vec<Controls>>),
    /// Something waits in `PENDING`.
    Write,
}

static PENDING: Mutex<BTreeMap<Setting, u32>> = Mutex::new(BTreeMap::new());

/// Talking to a monitor takes about 50 ms each time, so it all happens on one thread.
static MONITORS: LazyLock<Sender<Job>> = LazyLock::new(|| {
    let (sender, jobs) = mpsc::channel();
    let _ = std::thread::Builder::new().name("monitors".to_owned()).spawn(move || {
        let mut last = Vec::new();
        for job in jobs {
            match job {
                Job::Read(answer) => {
                    last = read_patiently(&last);
                    let _ = answer.send(last.clone());
                }
                Job::Write => {
                    let pending = std::mem::take(&mut *PENDING.lock().unwrap_or_else(PoisonError::into_inner));
                    if !pending.is_empty() {
                        write_controls(&pending);
                    }
                }
            }
        }
    });
    sender
});

pub fn controls() -> Vec<Controls> {
    let (answer, result) = mpsc::channel();
    let _ = MONITORS.send(Job::Read(answer));
    result.recv().unwrap_or_default()
}

/// Returns at once. While a slider is being dragged only the latest value reaches the monitor.
pub fn set_control(device: Option<&str>, control: Control, percent: u32) {
    let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
    pending.insert((device.map(str::to_owned), control), percent.min(100));
    let _ = MONITORS.send(Job::Write);
}

/// A monitor that has answered before is only busy: with a new resolution it takes a few seconds to listen again.
fn read_patiently(last: &[Controls]) -> Vec<Controls> {
    let went_silent = |now: &Controls| {
        let before = last.iter().find(|before| before.device == now.device);
        let lost = |before: Option<u32>, now: Option<u32>| before.is_some() && now.is_none();
        before.is_some_and(|before| lost(before.brightness, now.brightness) || lost(before.contrast, now.contrast))
    };
    let mut now = read_controls();
    for _ in 0..10 {
        if !now.iter().any(went_silent) {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        now = read_controls();
    }
    now
}
