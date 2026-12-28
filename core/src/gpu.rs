//! How busy the graphics card is.

#[cfg_attr(windows, path = "gpu/windows.rs")]
#[cfg_attr(target_os = "linux", path = "gpu/linux.rs")]
mod system;

mod nvidia;

use serde::Serialize;

pub use system::read;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub name: String,
    /// Percent.
    pub load: u32,
    pub temperature: Option<u32>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub watts: Option<u32>,
}
