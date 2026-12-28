//! Programs that start by themselves after signing in. Turning one off deletes nothing.

#[cfg_attr(windows, path = "startup/windows.rs")]
#[cfg_attr(target_os = "linux", path = "startup/linux.rs")]
mod system;

use serde::Serialize;

pub use system::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub source: Source,
    /// Depends on the source: a file, the name of a registry value, "package|task" or the path of a task.
    pub id: String,
    pub name: String,
    pub command: String,
    pub program: Option<String>,
    pub enabled: bool,
    pub needs_admin: bool,
}

/// Everyswitch started by itself: then only the icon next to the clock shows up.
pub const TRAY_FLAG: &str = "--tray";
