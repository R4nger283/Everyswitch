//! Services: programs that run in the background for the whole computer.

#[cfg_attr(windows, path = "services/windows.rs")]
#[cfg_attr(target_os = "linux", path = "services/linux.rs")]
mod system;

use serde::{Deserialize, Serialize};

pub use system::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Stopped,
    Starting,
    Stopping,
    Running,
    Resuming,
    Pausing,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartType {
    AutomaticDelayed,
    Automatic,
    Manual,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Start,
    Stop,
    Restart,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub id: String,
    pub name: String,
    pub description: String,
    pub state: State,
    pub pid: u32,
    pub start_type: StartType,
    pub program: Option<String>,
    /// Part of the system rather than of a program that was installed later.
    pub system: bool,
}
