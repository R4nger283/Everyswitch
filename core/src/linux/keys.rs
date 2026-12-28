//! Ctrl + Alt + K from anywhere.
//!
//! GNOME and Cinnamon keep a list of the user's own shortcuts, each with a command to start. KDE keeps those of all
//! programs and tells them when they are pressed. Both also work on Wayland, where no program hears the keys of
//! others. Everywhere else on X11 we ask for the keys ourselves.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt, GrabMode, ModMask};
use x11rb::rust_connection::RustConnection;

use super::desktop::Change;
use super::{Desktop, desktop, is_wayland};
use crate::{Error, Result, elevation, t};

/// Where a desktop keeps the shortcuts of the user.
struct Place {
    schema: &'static str,
    list: &'static str,
    /// The schema of one shortcut, followed by its folder.
    one: &'static str,
    folder: &'static str,
    /// What stands in the list: the whole folder or only its last part.
    in_list: &'static str,
    keys: &'static str,
}

const GNOME: Place = Place {
    schema: "org.gnome.settings-daemon.plugins.media-keys",
    list: "custom-keybindings",
    one: "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding",
    folder: "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/everyswitch/",
    in_list: "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/everyswitch/",
    keys: "'<Primary><Alt>k'",
};

const CINNAMON: Place = Place {
    schema: "org.cinnamon.desktop.keybindings",
    list: "custom-list",
    one: "org.cinnamon.desktop.keybindings.custom-keybinding",
    folder: "/org/cinnamon/desktop/keybindings/custom-keybindings/everyswitch/",
    in_list: "everyswitch",
    keys: "['<Primary><Alt>k']",
};

fn place() -> Option<&'static Place> {
    match desktop() {
        Desktop::Gnome => Some(&GNOME),
        Desktop::Cinnamon => Some(&CINNAMON),
        _ => None,
    }
}

pub fn are_offered() -> bool {
    place().is_some() || desktop() == Desktop::Plasma || !is_wayland()
}

/// The desktop starts Everyswitch with this flag. Where we listen ourselves, `pressed` is called instead.
pub fn set(on: bool, flag: &str, pressed: impl Fn() + Send + 'static) -> Result<()> {
    match place() {
        Some(place) => place.set(on, flag),
        None if desktop() == Desktop::Plasma => set_in_kde(on, pressed),
        None if is_wayland() => Err(Error::new(t!("Your system doesn't offer this"))),
        None => set_ourselves(on, pressed),
    }
}

impl Place {
    fn set(&self, on: bool, flag: &str) -> Result<()> {
        let list = super::desktop::setting(self.schema, self.list)
            .ok_or_else(|| Error::new(t!("Your system doesn't offer this")))?;
        let change = |schema: &str, key: &str, value: String| {
            Change::Setting { schema: schema.to_owned(), key: key.to_owned(), value }.apply()
        };
        if on {
            let one = format!("{}:{}", self.one, self.folder);
            let command = format!("{} {flag}", elevation::program()?.display());
            change(&one, "name", "'Everyswitch'".to_owned())?;
            change(&one, "command", format!("'{}'", command.replace('\'', "\\'")))?;
            change(&one, "binding", self.keys.to_owned())?;
        }
        let new = with(&list, self.in_list, on);
        if new == list { Ok(()) } else { change(self.schema, self.list, new) }
    }
}

/// `['a', 'b']` with or without a member. An empty list is written `@as []`.
fn with(list: &str, member: &str, on: bool) -> String {
    let mut members: Vec<&str> = list
        .trim_start_matches("@as")
        .trim()
        .trim_matches(['[', ']'])
        .split(',')
        .map(|part| part.trim().trim_matches('\''))
        .filter(|part| !part.is_empty())
        .collect();
    members.retain(|other| *other != member);
    if on {
        members.push(member);
    }
    if members.is_empty() {
        "@as []".to_owned()
    } else {
        format!("[{}]", members.iter().map(|member| format!("'{member}'")).collect::<Vec<_>>().join(", "))
    }
}

// ---- KDE -----------------------------------------------------------------------------------

fn set_in_kde(on: bool, pressed: impl Fn() + Send + 'static) -> Result<()> {
    const SERVICE: &str = "org.kde.kglobalaccel";
    const PROGRAM: &str = "everyswitch";
    const ACTION: &str = "open";
    // Ctrl, Alt and K, the way Qt counts them.
    const KEYS: i32 = 0x0400_0000 | 0x0800_0000 | 0x4B;
    // Whoever chose other keys in the settings of KDE keeps them.
    const IN_USE: u32 = 2;
    static LISTENS: AtomicBool = AtomicBool::new(false);

    let bus = super::session_bus()?;
    let keeper = super::object(bus, SERVICE, "/kglobalaccel", "org.kde.KGlobalAccel")?;
    let forget = || super::ask::<_, bool>(&keeper, "unregister", &(PROGRAM, ACTION));
    if !on {
        forget()?;
        return Ok(());
    }
    let words = t!("Open the command box");
    let id = [PROGRAM, ACTION, "Everyswitch", words.as_str()];
    super::ask::<_, ()>(&keeper, "doRegister", &(id.as_slice(),))?;
    let keys: Vec<i32> = super::ask(&keeper, "setShortcut", &(id.as_slice(), [KEYS].as_slice(), IN_USE))?;
    if keys.iter().all(|key| *key == 0) {
        forget()?;
        return Err(Error::new(t!("Ctrl + Alt + K already belongs to another program")));
    }
    if !LISTENS.swap(true, Ordering::Relaxed) {
        let ours = super::object(bus, SERVICE, "/component/everyswitch", "org.kde.kglobalaccel.Component")?;
        let presses = ours.receive_signal("globalShortcutPressed")?;
        std::thread::spawn(move || presses.for_each(|_| pressed()));
    }
    Ok(())
}

// ---- without the help of a desktop ---------------------------------------------------------

struct Keys {
    connection: RustConnection,
    root: u32,
    code: u8,
}

/// The connection stays open once it was needed; without the keys nothing arrives on it.
static KEYS: OnceLock<Keys> = OnceLock::new();

fn set_ourselves(on: bool, pressed: impl Fn() + Send + 'static) -> Result<()> {
    if KEYS.get().is_none() {
        if !on {
            return Ok(());
        }
        let keys = connect().ok_or_else(|| Error::new(t!("Your system doesn't offer this")))?;
        if KEYS.set(keys).is_ok() {
            std::thread::spawn(move || {
                while let Some(event) = KEYS.get().and_then(|keys| keys.connection.wait_for_event().ok()) {
                    if matches!(event, Event::KeyPress(_)) {
                        pressed();
                    }
                }
            });
        }
    }
    let Some(keys) = KEYS.get() else { return Ok(()) };
    keys.grab(on).map_err(|_| Error::new(t!("Ctrl + Alt + K already belongs to another program")))
}

fn connect() -> Option<Keys> {
    const K: u32 = 0x6B;
    let (connection, screen) = x11rb::connect(None).ok()?;
    let setup = connection.setup();
    let root = setup.roots.get(screen)?.root;
    let (first, last) = (setup.min_keycode, setup.max_keycode);
    let map = connection.get_keyboard_mapping(first, last - first + 1).ok()?.reply().ok()?;
    let at = map.keysyms.chunks(usize::from(map.keysyms_per_keycode).max(1)).position(|symbols| symbols.contains(&K))?;
    Some(Keys { connection, root, code: first + at as u8 })
}

impl Keys {
    fn grab(&self, on: bool) -> std::result::Result<(), Box<dyn std::error::Error>> {
        // Num Lock and Caps Lock count as pressed keys too.
        for locks in [ModMask::default(), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
            let with = ModMask::CONTROL | ModMask::M1 | locks;
            if on {
                self.connection.grab_key(false, self.root, with, self.code, GrabMode::ASYNC, GrabMode::ASYNC)?.check()?;
            } else {
                self.connection.ungrab_key(self.code, self.root, with)?.check()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_of_shortcuts() {
        assert_eq!(with("@as []", "a", true), "['a']");
        assert_eq!(with("['x', 'a']", "a", true), "['x', 'a']");
        assert_eq!(with("['x', 'a']", "a", false), "['x']");
        assert_eq!(with("['a']", "a", false), "@as []");
    }
}
