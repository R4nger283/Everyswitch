//! What can be started from the start menu.

#[cfg_attr(windows, path = "apps/windows.rs")]
#[cfg_attr(target_os = "linux", path = "apps/linux.rs")]
mod system;

use serde::Serialize;

pub use system::*;

#[derive(Clone, Debug, Serialize)]
pub struct App {
    /// What the system calls it.
    pub id: String,
    pub name: String,
    /// Where its icon comes from.
    pub icon: String,
    /// More words that find it.
    #[serde(skip)]
    pub keywords: String,
}
