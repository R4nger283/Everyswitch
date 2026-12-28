//! Players offer themselves on the message bus of the user, under names that all begin the same way (MPRIS).

use std::collections::HashMap;

use zbus::blocking::{Connection, Proxy, fdo::DBusProxy};
use zbus::zvariant::OwnedValue;

use super::{Button, NowPlaying};
use crate::{Error, Result, linux, t};

const NAMES: &str = "org.mpris.MediaPlayer2.";

fn player(bus: &Connection) -> Result<Option<Proxy<'static>>> {
    let names = DBusProxy::new(bus)?.list_names()?;
    let players = names.iter().map(|name| name.as_str()).filter(|name| name.starts_with(NAMES));
    let mut best: Option<(u8, Proxy<'static>)> = None;
    for name in players {
        let player = Proxy::new(bus, name.to_owned(), "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player")?;
        let rank = match player.get_property::<String>("PlaybackStatus").as_deref() {
            Ok("Playing") => 2,
            Ok("Paused") => 1,
            // Open, but nothing in it.
            _ => continue,
        };
        if best.as_ref().is_none_or(|(before, _)| rank > *before) {
            best = Some((rank, player));
        }
    }
    Ok(best.map(|(_, player)| player))
}

pub fn now_playing() -> Option<NowPlaying> {
    let player = player(linux::session_bus().ok()?).ok()??;
    let data: HashMap<String, OwnedValue> = player.get_property("Metadata").ok()?;
    let text = |key: &str| data.get(key).and_then(|value| <&str>::try_from(value).ok()).map(|text| text.trim().to_owned());
    let title = text("xesam:title").filter(|title| !title.is_empty())?;
    let artists =
        data.get("xesam:artist").and_then(|value| Vec::<String>::try_from(value.try_clone().ok()?).ok()).unwrap_or_default();
    let playing = player.get_property::<String>("PlaybackStatus").is_ok_and(|status| status == "Playing");
    Some(NowPlaying { title, artist: artists.join(", ").trim().to_owned(), playing })
}

pub fn press(button: Button) -> Result<()> {
    let player = player(linux::session_bus()?)?.ok_or_else(|| Error::new(t!("Nothing is playing")))?;
    let method = match button {
        Button::PlayPause => "PlayPause",
        Button::Next => "Next",
        Button::Previous => "Previous",
    };
    player.call_method(method, &())?;
    Ok(())
}
