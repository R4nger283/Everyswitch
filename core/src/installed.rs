//! Installed programs: the list, removing one, and updates.

#[cfg_attr(windows, path = "installed/windows.rs")]
#[cfg_attr(target_os = "linux", path = "installed/linux.rs")]
mod system;

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Serialize;

use crate::{Error, Result, t};

pub use system::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// `None` when the program doesn't say.
    pub size: Option<u64>,
    /// `YYYY-MM-DD`
    pub installed: Option<String>,
    /// A file whose icon stands for the program.
    pub icon: Option<String>,
    pub folder: Option<String>,
    /// Where it comes from, if that isn't the usual way: "Microsoft Store", "Flatpak".
    pub origin: Option<&'static str>,
    /// It asks its own questions before it goes.
    pub own_uninstaller: bool,
    /// The command line that Windows has for it.
    #[cfg(windows)]
    #[serde(skip)]
    uninstall: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Update {
    /// Where its icon comes from, if we know.
    pub icon: Option<String>,
    pub id: String,
    pub name: String,
    pub current: String,
    pub available: String,
}

/// Runs a package manager to its end. Gives back its exit code and what it wrote.
fn run(command: &mut Command, cancel: &AtomicBool) -> Result<(i32, String)> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let pipe = child.stdout.take();
    let output = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.map(|mut pipe| pipe.read_to_end(&mut bytes));
        String::from_utf8_lossy(&bytes).into_owned()
    });
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((status.code().unwrap_or(1), output.join().unwrap_or_default()));
        }
        if cancel.load(Ordering::Relaxed) {
            child.kill()?;
            return Err(Error::cancelled(t!("Canceled")));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
