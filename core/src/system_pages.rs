//! Shortcuts to the settings windows of the system itself, for everything Everyswitch doesn't have.

#[cfg_attr(windows, path = "system_pages/windows.rs")]
#[cfg_attr(target_os = "linux", path = "system_pages/linux.rs")]
mod system;

use serde::Serialize;

pub use system::{all, open};

#[derive(Clone, Debug, Serialize)]
pub struct Page {
    /// Also the id of the page.
    pub target: String,
    pub name: String,
    /// More words that find it.
    pub keywords: String,
    /// Belongs to the monitors, so the page for those shows it too.
    pub display: bool,
}
