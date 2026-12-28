//! How the mouse and the keyboard feel.

#[cfg_attr(windows, path = "input/windows.rs")]
#[cfg_attr(target_os = "linux", path = "input/linux.rs")]
mod system;

use serde::{Deserialize, Serialize};

pub use system::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Number {
    MouseSpeed,
    WheelLines,
    KeyRepeat,
    KeyDelay,
}

impl Number {
    pub const ALL: [Self; 4] = [Self::MouseSpeed, Self::WheelLines, Self::KeyRepeat, Self::KeyDelay];

    pub fn range(self) -> (u32, u32) {
        match self {
            Self::MouseSpeed => (1, 20),
            Self::WheelLines => (1, 50),
            Self::KeyRepeat => (0, 31),
            Self::KeyDelay => (0, 3),
        }
    }
}
