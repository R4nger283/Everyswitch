//! The song or video that is playing, from whichever program plays it.

use serde::{Deserialize, Serialize};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

use crate::{Error, Result, t, win};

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

fn session() -> windows::core::Result<Session> {
    win::init_com();
    Manager::RequestAsync()?.join()?.GetCurrentSession()
}

pub fn now_playing() -> Option<NowPlaying> {
    let session = session().ok()?;
    let media = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = media.Title().ok()?.to_string().trim().to_owned();
    if title.is_empty() {
        return None;
    }
    let artist = media.Artist().map(|artist| artist.to_string().trim().to_owned()).unwrap_or_default();
    let status = session.GetPlaybackInfo().and_then(|info| info.PlaybackStatus());
    Some(NowPlaying { title, artist, playing: status.is_ok_and(|status| status == Status::Playing) })
}

pub fn press(button: Button) -> Result<()> {
    let nothing = || Error::new(t!("Nothing is playing"));
    let session = session().map_err(|_| nothing())?;
    let done = match button {
        Button::PlayPause => session.TryTogglePlayPauseAsync()?,
        Button::Next => session.TrySkipNextAsync()?,
        Button::Previous => session.TrySkipPreviousAsync()?,
    };
    if done.join()? { Ok(()) } else { Err(nothing()) }
}
