//! The song or video that is playing, from whichever program plays it.

#[cfg_attr(windows, path = "media/windows.rs")]
#[cfg_attr(target_os = "linux", path = "media/linux.rs")]
mod system;

use serde::{Deserialize, Serialize};

pub use system::{now_playing, press};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Button {
    PlayPause,
    Next,
    Previous,
}
