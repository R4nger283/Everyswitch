//! Everything Everyswitch reads from and changes on the computer. The window lives in `app/`.
//!
//! Every change goes through [`operation::run`], which remembers how to undo it.
//! Most functions talk to the system directly and can take a moment, so call them off the UI thread.
//!
//! What Windows and Linux have in common is in `<name>.rs`; `<name>/windows.rs` and `<name>/linux.rs` do the work.

pub mod lang;
mod macros;

pub mod apps;
pub mod audio;
pub mod automatic;
pub mod base64;
pub mod command_box;
pub mod console;
#[cfg(windows)]
pub mod debloat;
pub mod devices;
pub mod disk;
pub mod display;
pub mod elevation;
pub mod error;
pub mod files;
pub mod gpu;
pub mod history;
pub mod icons;
pub mod input;
pub mod installed;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod media;
pub mod metrics;
pub mod network;
pub mod notice;
pub mod open_windows;
pub mod operation;
pub mod optimizer;
pub mod power;
pub mod processes;
#[cfg(windows)]
pub mod registry;
#[cfg(windows)]
pub mod restore_point;
pub mod scenes;
pub mod services;
pub mod settings;
pub mod shortcuts;
pub mod startup;
pub mod storage;
pub mod system_pages;
#[cfg(windows)]
pub mod tasks;
pub mod text;
pub mod time;
pub mod tweaks;
pub mod updates;
#[cfg(windows)]
pub mod win;

#[cfg(test)]
mod testing;

pub use error::{Error, Result};

/// Runs the calls that never open a window: the elevated helper, the timer waiter and the keys of the user.
/// `None` when the arguments ask for none of them.
pub fn run_command_line(arguments: &[String]) -> Option<i32> {
    match arguments {
        [flag, payload] if flag == elevation::FLAG => Some(elevation::run_helper(payload)),
        [flag, action, time] if flag == power::WAIT_FLAG => Some(power::wait_and_run(action, time)),
        [flag, keys] if flag == shortcuts::FLAG => Some(shortcuts::press_and_leave(keys)),
        _ => None,
    }
}
