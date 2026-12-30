//! Keys that do something from anywhere: "Ctrl+Alt+M" turns the microphone off and on.

use std::fmt;
use std::str::FromStr;
use std::sync::mpsc;

use serde::{Deserialize, Serialize};

use crate::audio::{self, MASTER, MICROPHONE};
use crate::{Error, Result, command_box, console, display, notice, scenes, settings, t};

/// The desktop starts Everyswitch with this flag and the keys, where it keeps the keys itself.
pub const FLAG: &str = "--shortcut";

/// Opens the command box, if the user wants it.
pub const BOX: &str = "Ctrl+Alt+K";

/// Some keys together, written like "Ctrl+Alt+K".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Keys {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    /// The key with the Windows logo.
    pub system: bool,
    pub key: Key,
}

/// One key, by its name and by the numbers it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    /// For Windows.
    pub code: u16,
    /// For X11.
    pub symbol: u32,
    /// For KDE.
    pub qt: i32,
    /// For GNOME and Cinnamon.
    pub gtk: String,
}

impl Key {
    pub fn named(name: &str) -> Option<Self> {
        const OTHERS: [(&str, u16, u32, i32, &str); 12] = [
            ("Space", 0x20, 0x20, 0x20, "space"),
            ("Pause", 0x13, 0xFF13, 0x0100_0008, "Pause"),
            ("PageUp", 0x21, 0xFF55, 0x0100_0016, "Page_Up"),
            ("PageDown", 0x22, 0xFF56, 0x0100_0017, "Page_Down"),
            ("End", 0x23, 0xFF57, 0x0100_0011, "End"),
            ("Home", 0x24, 0xFF50, 0x0100_0010, "Home"),
            ("Left", 0x25, 0xFF51, 0x0100_0012, "Left"),
            ("Up", 0x26, 0xFF52, 0x0100_0013, "Up"),
            ("Right", 0x27, 0xFF53, 0x0100_0014, "Right"),
            ("Down", 0x28, 0xFF54, 0x0100_0015, "Down"),
            ("Insert", 0x2D, 0xFF63, 0x0100_0006, "Insert"),
            ("Delete", 0x2E, 0xFFFF, 0x0100_0007, "Delete"),
        ];
        let key = |code: u16, symbol: u32, qt: i32, gtk: String| Self { name: name.to_owned(), code, symbol, qt, gtk };
        let number = |prefix: &str| name.strip_prefix(prefix)?.parse::<u8>().ok();
        if let [letter] = name.as_bytes()
            && (letter.is_ascii_uppercase() || letter.is_ascii_digit())
        {
            let small = letter.to_ascii_lowercase();
            return Some(key(u16::from(*letter), u32::from(small), i32::from(*letter), char::from(small).to_string()));
        }
        if let Some(n @ 1..=24) = number("F") {
            let n = n - 1;
            return Some(key(0x70 + u16::from(n), 0xFFBE + u32::from(n), 0x0100_0030 + i32::from(n), name.to_owned()));
        }
        if let Some(n @ 0..=9) = number("Num") {
            let qt = 0x2000_0030 + i32::from(n);
            return Some(key(0x60 + u16::from(n), 0xFFB0 + u32::from(n), qt, format!("KP_{n}")));
        }
        let (_, code, symbol, qt, gtk) = OTHERS.into_iter().find(|other| other.0 == name)?;
        Some(key(code, symbol, qt, gtk.to_owned()))
    }

    /// Hardly any keyboard has them, so nobody misses them when they do something else.
    fn may_stand_alone(&self) -> bool {
        self.name == "Pause" || (0x7C..=0x87).contains(&self.code)
    }
}

impl Keys {
    /// One key alone, or together with Ctrl, belongs to the programs: nobody could copy any more.
    fn are_usable(&self) -> bool {
        let held = [self.control, self.alt, self.shift, self.system].into_iter().filter(|held| *held).count();
        held >= 2 || (held == 0 && self.key.may_stand_alone())
    }

    /// The same in small letters and with lines, as the name of a folder.
    #[cfg(target_os = "linux")]
    pub fn id(&self) -> String {
        self.to_string().to_lowercase().replace('+', "-")
    }
}

impl fmt::Display for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = [("Ctrl", self.control), ("Alt", self.alt), ("Shift", self.shift), (SYSTEM_KEY, self.system)];
        for (name, _) in held.into_iter().filter(|(_, held)| *held) {
            write!(f, "{name}+")?;
        }
        f.write_str(&self.key.name)
    }
}

const SYSTEM_KEY: &str = if cfg!(windows) { "Win" } else { "Super" };

impl FromStr for Keys {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = parts.pop().and_then(Key::named).ok_or_else(|| Error::new(t!("This key can't be used")))?;
        let mut holds = |name: &str| {
            let before = parts.len();
            parts.retain(|part| *part != name);
            parts.len() < before
        };
        let keys = Self { control: holds("Ctrl"), alt: holds("Alt"), shift: holds("Shift"), system: holds(SYSTEM_KEY), key };
        if parts.is_empty() && keys.are_usable() {
            Ok(keys)
        } else {
            let names = format!("Ctrl, Alt, Shift, {SYSTEM_KEY}");
            Err(Error::new(t!("Hold at least two of {0} together with another key", names)))
        }
    }
}

impl TryFrom<String> for Keys {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        text.parse()
    }
}

impl From<Keys> for String {
    fn from(keys: Keys) -> Self {
        keys.to_string()
    }
}

/// What happens when the keys are pressed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Does {
    Microphone,
    Sound,
    NextOutput,
    ScreenOff,
    Scene { name: String },
    Command { command: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub keys: Keys,
    pub does: Does,
}

impl Does {
    pub fn title(&self) -> String {
        match self {
            Self::Microphone => t!("Microphone on or off"),
            Self::Sound => t!("Sound on or off"),
            Self::NextOutput => t!("Next sound output"),
            Self::ScreenOff => t!("Turn off the screen"),
            Self::Scene { name } => t!("Scene: {0}", name),
            Self::Command { command } => t!("Command: {0}", command),
        }
    }

    /// `say` gets what happened, for somebody who doesn't see our window.
    fn run(&self, say: &dyn Fn(&str)) -> Result<()> {
        match self {
            Self::Microphone => say(&flip(MICROPHONE, &t!("Microphone"))?),
            Self::Sound => say(&flip(MASTER, &t!("Sound"))?),
            Self::NextOutput => say(&next_output()?),
            Self::ScreenOff => display::turn_off()?,
            Self::Scene { name } => {
                let failed = scenes::apply(name)?;
                say(&command_box::failure_text(name, &failed).unwrap_or_default());
            }
            Self::Command { command } => {
                say(&self.title());
                let (end, ended) = mpsc::channel();
                let _running = console::run(command, move |lines| {
                    if let Some(console::Line::End(code)) = lines.last() {
                        let _ = end.send(*code);
                    }
                })?;
                if let Ok(code) = ended.recv()
                    && code != 0
                {
                    return Err(Error::new(t!("Ended with code {0}", code)));
                }
            }
        }
        Ok(())
    }
}

fn flip(fader: &str, name: &str) -> Result<String> {
    let state = audio::read()?;
    // Without a microphone this says so.
    let muted = state.faders.iter().find(|other| other.id == fader).is_some_and(|fader| fader.muted);
    audio::set_muted(fader, !muted)?;
    Ok(if muted { t!("{0}: on", name) } else { t!("{0}: off", name) })
}

fn next_output() -> Result<String> {
    let outputs = audio::read()?.outputs;
    let now = outputs.iter().position(|device| device.is_default).map_or(0, |at| at + 1);
    let next = outputs.get(now).or(outputs.first()).ok_or_else(|| Error::new(t!("No speaker or headphones found")))?;
    if !next.is_default {
        audio::make_default(&next.id, None)?;
    }
    Ok(t!("Sound goes to {0}", next.name))
}

/// Somebody has pressed the keys. Waits until everything is done.
pub fn press(keys: &Keys) {
    let shortcut = settings::current().shortcuts.into_iter().find(|shortcut| shortcut.keys == *keys);
    if let Some(shortcut) = shortcut
        && let Err(error) = shortcut.does.run(&|text| notice::show(text, false))
    {
        notice::show(&error.message, true);
    }
}

/// The desktop has started this program only for the keys.
pub fn press_and_leave(keys: &str) -> i32 {
    settings::speak();
    keys.parse().map_or(1, |keys| {
        press(&keys);
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_the_way_people_say_them() {
        let written = ["Ctrl+Alt+K", "Ctrl+Shift+F5", "Alt+Shift+Num7", "Ctrl+Alt+Shift+PageUp", "F13", "Pause"];
        for text in written {
            assert_eq!(text.parse::<Keys>().map(|keys| keys.to_string()), Ok(text.to_owned()));
        }
        assert!(BOX.parse::<Keys>().is_ok());
    }

    #[test]
    fn keys_that_others_need_are_refused() {
        let refused = ["", "K", "Ctrl+C", "Shift+A", "Alt+F4", "F5", "Ctrl+Pause", "Ctrl+Alt", "Ctrl+Alt+ş", "Ctrl+Alt+F25"];
        for text in refused.into_iter().chain(["Ctrl+Alt+Num10", "Ctrl+Alt+Enter", "Ctrl+Ctrl+K", "Hyper+Ctrl+Alt+K"]) {
            assert!(text.parse::<Keys>().is_err(), "{text}");
        }
    }

    #[test]
    fn keys_have_their_numbers() {
        let codes = |name| Key::named(name).map(|key| (key.code, key.symbol, key.qt, key.gtk));
        assert_eq!(codes("K"), Some((0x4B, 0x6B, 0x4B, "k".to_owned())));
        assert_eq!(codes("7"), Some((0x37, 0x37, 0x37, "7".to_owned())));
        assert_eq!(codes("F12"), Some((0x7B, 0xFFC9, 0x0100_003B, "F12".to_owned())));
        assert_eq!(codes("Num0"), Some((0x60, 0xFFB0, 0x2000_0030, "KP_0".to_owned())));
        assert_eq!(codes("Delete"), Some((0x2E, 0xFFFF, 0x0100_0007, "Delete".to_owned())));
    }

    #[test]
    fn shortcuts_survive_as_json() {
        let json = r#"{"keys":"Ctrl+Alt+1","does":{"type":"scene","name":"Oyun"}}"#;
        let shortcut = serde_json::from_str::<Shortcut>(json);
        assert_eq!(shortcut.as_ref().map(|shortcut| &shortcut.does).ok(), Some(&Does::Scene { name: "Oyun".into() }));
        assert_eq!(shortcut.ok().and_then(|shortcut| serde_json::to_string(&shortcut).ok()).as_deref(), Some(json));
    }
}
