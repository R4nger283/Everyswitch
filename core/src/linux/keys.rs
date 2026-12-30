//! Keys that work from anywhere.
//!
//! GNOME and Cinnamon keep a list of the user's own shortcuts, each with a command to start. KDE keeps those of all
//! programs and tells them when they are pressed. Both also work on Wayland, where no program hears the keys of
//! others. Everywhere else on X11 we ask for the keys ourselves.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{ConnectionExt, GrabMode, ModMask};
use x11rb::rust_connection::RustConnection;

use super::desktop::Change;
use super::{Desktop, desktop, is_wayland};
use crate::shortcuts::Keys;
use crate::{Error, Result, elevation, t};

/// Some keys, and what the desktop has to know about them.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub keys: Keys,
    /// Small letters and lines.
    pub id: String,
    /// What they do, for the settings of the desktop.
    pub title: String,
    /// For Everyswitch, when the desktop starts it because of the keys.
    pub arguments: String,
}

/// The id of the keys for the command box.
pub const BOX: &str = "open";

type Pressed = Arc<dyn Fn(&Keys) + Send + Sync>;

/// Where a desktop keeps the shortcuts of the user.
struct Place {
    schema: &'static str,
    list: &'static str,
    /// The schema of one shortcut, followed by its folder.
    one: &'static str,
    /// The folder of all of them.
    folder: &'static str,
    /// Whether the list has whole folders and not only their last parts.
    lists_folders: bool,
    /// Whether one shortcut can have several keys.
    has_many_keys: bool,
}

const GNOME: Place = Place {
    schema: "org.gnome.settings-daemon.plugins.media-keys",
    list: "custom-keybindings",
    one: "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding",
    folder: "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/",
    lists_folders: true,
    has_many_keys: false,
};

const CINNAMON: Place = Place {
    schema: "org.cinnamon.desktop.keybindings",
    list: "custom-list",
    one: "org.cinnamon.desktop.keybindings.custom-keybinding",
    folder: "/org/cinnamon/desktop/keybindings/custom-keybindings/",
    lists_folders: false,
    has_many_keys: true,
};

fn place() -> Option<&'static Place> {
    match desktop() {
        Desktop::Gnome => Some(&GNOME),
        Desktop::Cinnamon => Some(&CINNAMON),
        _ => None,
    }
}

pub fn are_offered() -> bool {
    match place() {
        Some(place) => place.members().is_some(),
        None => desktop() == Desktop::Plasma || !is_wayland(),
    }
}

/// From now on these keys count and no others. Answers with those that another program has. GNOME and Cinnamon start
/// Everyswitch with the arguments; everywhere else `pressed` is called.
pub fn listen(wanted: Vec<Wanted>, pressed: impl Fn(&Keys) + Send + Sync + 'static) -> Result<Vec<Keys>> {
    let (of_linux, wanted): (Vec<_>, Vec<_>) = wanted.into_iter().partition(|one| belong_to_linux(&one.keys));
    let mut refused = match place() {
        Some(place) => place.keep(&wanted).map(|()| Vec::new()),
        None if desktop() == Desktop::Plasma => listen_in_kde(wanted, Arc::new(pressed)),
        None if is_wayland() => Err(Error::new(t!("Your system doesn't offer this"))),
        None => listen_ourselves(wanted, Arc::new(pressed)),
    }?;
    refused.extend(of_linux.into_iter().map(|one| one.keys));
    Ok(refused)
}

/// Ctrl + Alt + F1 to F12 go to another console, and no program ever hears of them.
fn belong_to_linux(keys: &Keys) -> bool {
    const F1: u16 = 0x70;
    const F12: u16 = 0x7B;
    keys.control && keys.alt && !keys.shift && !keys.system && (F1..=F12).contains(&keys.key.code)
}

/// `<Primary><Alt>k`
fn for_gtk(keys: &Keys) -> String {
    let held = [("<Primary>", keys.control), ("<Alt>", keys.alt), ("<Shift>", keys.shift), ("<Super>", keys.system)];
    held.into_iter().filter(|(_, held)| *held).map(|(name, _)| name).chain([keys.key.gtk.as_str()]).collect()
}

impl Place {
    /// The name of our folder. The first version had only the one for the command box.
    fn name_of(wanted: &Wanted) -> String {
        if wanted.id == BOX { "everyswitch".to_owned() } else { format!("everyswitch-{}", wanted.id) }
    }

    fn in_list(&self, name: &str) -> String {
        if self.lists_folders { format!("{}{name}/", self.folder) } else { name.to_owned() }
    }

    /// The list as it is now. Not every system with this desktop has one.
    fn members(&self) -> Option<String> {
        super::desktop::setting(self.schema, self.list)
    }

    fn keep(&self, wanted: &[Wanted]) -> Result<()> {
        let list = self.members().ok_or_else(|| Error::new(t!("Your system doesn't offer this")))?;
        let change = |schema: &str, key: &str, value: String| {
            Change::Setting { schema: schema.to_owned(), key: key.to_owned(), value }.apply()
        };
        let quoted = |text: &str| format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"));
        for keys in wanted {
            let one = format!("{}:{}{}/", self.one, self.folder, Self::name_of(keys));
            let binding = quoted(&for_gtk(&keys.keys));
            let binding = if self.has_many_keys { format!("[{binding}]") } else { binding };
            change(&one, "name", quoted(&format!("Everyswitch: {}", keys.title)))?;
            change(&one, "command", quoted(&format!("{} {}", elevation::program()?.display(), keys.arguments)))?;
            change(&one, "binding", binding)?;
        }
        let ours: Vec<String> = wanted.iter().map(|keys| self.in_list(&Self::name_of(keys))).collect();
        let new = with(&list, &ours);
        if new == list { Ok(()) } else { change(self.schema, self.list, new) }
    }
}

/// `['a', 'b']` with these members of ours and no others of ours. An empty list is written `@as []`.
fn with(list: &str, ours: &[String]) -> String {
    let is_ours = |member: &str| {
        let name = member.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        name == "everyswitch" || name.starts_with("everyswitch-")
    };
    let mut members: Vec<&str> = list
        .trim_start_matches("@as")
        .trim()
        .trim_matches(['[', ']'])
        .split(',')
        .map(|part| part.trim().trim_matches('\''))
        .filter(|part| !part.is_empty())
        .collect();
    members.retain(|member| !is_ours(member) || ours.iter().any(|our| our == member));
    for our in ours {
        if !members.contains(&our.as_str()) {
            members.push(our);
        }
    }
    if members.is_empty() {
        "@as []".to_owned()
    } else {
        format!("[{}]", members.iter().map(|member| format!("'{member}'")).collect::<Vec<_>>().join(", "))
    }
}

// ---- KDE -----------------------------------------------------------------------------------

/// The keys the way Qt counts them.
fn for_qt(keys: &Keys) -> i32 {
    let held = [(0x0400_0000, keys.control), (0x0800_0000, keys.alt), (0x0200_0000, keys.shift), (0x1000_0000, keys.system)];
    held.into_iter().filter(|(_, held)| *held).fold(keys.key.qt, |all, (number, _)| all | number)
}

fn listen_in_kde(wanted: Vec<Wanted>, pressed: Pressed) -> Result<Vec<Keys>> {
    const SERVICE: &str = "org.kde.kglobalaccel";
    const PROGRAM: &str = "everyswitch";
    // Whoever chose other keys in the settings of KDE keeps them.
    const IN_USE: u32 = 2;
    static LISTENS: AtomicBool = AtomicBool::new(false);
    static KNOWN: Mutex<Vec<Wanted>> = Mutex::new(Vec::new());

    let bus = super::session_bus()?;
    let keeper = super::object(bus, SERVICE, "/kglobalaccel", "org.kde.KGlobalAccel")?;
    let forget = |id: &str| super::ask::<_, bool>(&keeper, "unregister", &(PROGRAM, id));
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    for old in known.iter().filter(|old| wanted.iter().all(|new| new.id != old.id)) {
        forget(&old.id)?;
    }
    let (mut kept, mut refused) = (Vec::new(), Vec::new());
    for one in wanted {
        let id = [PROGRAM, one.id.as_str(), "Everyswitch", one.title.as_str()];
        super::ask::<_, ()>(&keeper, "doRegister", &(id.as_slice(),))?;
        let keys = [for_qt(&one.keys)];
        let keys: Vec<i32> = super::ask(&keeper, "setShortcut", &(id.as_slice(), keys.as_slice(), IN_USE))?;
        if keys.iter().all(|key| *key == 0) {
            forget(&one.id)?;
            refused.push(one.keys);
        } else {
            kept.push(one);
        }
    }
    let is_empty = kept.is_empty();
    *known = kept;
    drop(known);
    if !is_empty && !LISTENS.swap(true, Ordering::Relaxed) {
        let ours = super::object(bus, SERVICE, "/component/everyswitch", "org.kde.kglobalaccel.Component")?;
        let presses = ours.receive_signal("globalShortcutPressed")?;
        std::thread::spawn(move || {
            for press in presses {
                let Ok((_, id, _)) = press.body().deserialize::<(String, String, i64)>() else { continue };
                let known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
                let keys = known.iter().find(|one| one.id == id).map(|one| one.keys.clone());
                drop(known);
                if let Some(keys) = keys {
                    pressed(&keys);
                }
            }
        });
    }
    Ok(refused)
}

// ---- without the help of a desktop ---------------------------------------------------------

struct Listener {
    connection: RustConnection,
    root: u32,
    first: u8,
    per_key: usize,
    /// What the keys stand for, one after another.
    symbols: Vec<u32>,
    grabbed: Mutex<Vec<Grabbed>>,
}

struct Grabbed {
    code: u8,
    held: u16,
    keys: Keys,
}

/// The connection stays open once it was needed; without the keys nothing arrives on it.
static LISTENER: OnceLock<Listener> = OnceLock::new();

fn listen_ourselves(wanted: Vec<Wanted>, pressed: Pressed) -> Result<Vec<Keys>> {
    if LISTENER.get().is_none() {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let listener = connect().ok_or_else(|| Error::new(t!("Your system doesn't offer this")))?;
        if LISTENER.set(listener).is_ok() {
            std::thread::spawn(move || {
                while let Some((listener, event)) =
                    LISTENER.get().and_then(|l| Some((l, l.connection.wait_for_event().ok()?)))
                {
                    if let Event::KeyPress(press) = event
                        && let Some(keys) = listener.find(press.detail, u16::from(press.state))
                    {
                        pressed(&keys);
                    }
                }
            });
        }
    }
    let Some(listener) = LISTENER.get() else { return Ok(Vec::new()) };
    Ok(listener.replace(wanted.into_iter().map(|one| one.keys)))
}

fn connect() -> Option<Listener> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let setup = connection.setup();
    let root = setup.roots.get(screen)?.root;
    let (first, last) = (setup.min_keycode, setup.max_keycode);
    let map = connection.get_keyboard_mapping(first, last - first + 1).ok()?.reply().ok()?;
    let per_key = usize::from(map.keysyms_per_keycode).max(1);
    Some(Listener { connection, root, first, per_key, symbols: map.keysyms, grabbed: Mutex::default() })
}

/// The Windows key is the fourth modifier everywhere.
fn held(keys: &Keys) -> ModMask {
    let held = [
        (ModMask::CONTROL, keys.control),
        (ModMask::M1, keys.alt),
        (ModMask::SHIFT, keys.shift),
        (ModMask::M4, keys.system),
    ];
    held.into_iter().filter(|(_, held)| *held).fold(ModMask::default(), |all, (one, _)| all | one)
}

impl Listener {
    fn find(&self, code: u8, state: u16) -> Option<Keys> {
        let state = state & u16::from(ModMask::CONTROL | ModMask::M1 | ModMask::SHIFT | ModMask::M4);
        let grabbed = self.grabbed.lock().unwrap_or_else(PoisonError::into_inner);
        grabbed.iter().find(|one| one.code == code && one.held == state).map(|one| one.keys.clone())
    }

    /// Lets go of the old ones and asks for the new ones. Answers with those that another program has.
    fn replace(&self, wanted: impl Iterator<Item = Keys>) -> Vec<Keys> {
        let mut grabbed = self.grabbed.lock().unwrap_or_else(PoisonError::into_inner);
        for old in grabbed.drain(..) {
            let _ = self.grab(old.code, held(&old.keys), false);
        }
        let mut refused = Vec::new();
        for keys in wanted {
            let at = self.symbols.chunks(self.per_key).position(|symbols| symbols.contains(&keys.key.symbol));
            let code = at.map(|at| self.first + at as u8);
            match code.filter(|code| self.grab(*code, held(&keys), true).is_ok()) {
                Some(code) => grabbed.push(Grabbed { code, held: held(&keys).into(), keys }),
                None => {
                    // Another program may have them only together with Caps Lock, say.
                    let _ = code.map(|code| self.grab(code, held(&keys), false));
                    refused.push(keys);
                }
            }
        }
        refused
    }

    fn grab(&self, code: u8, held: ModMask, on: bool) -> std::result::Result<(), Box<dyn std::error::Error>> {
        // Num Lock and Caps Lock count as pressed keys too.
        for locks in [ModMask::default(), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
            let with = held | locks;
            if on {
                self.connection.grab_key(false, self.root, with, code, GrabMode::ASYNC, GrabMode::ASYNC)?.check()?;
            } else {
                self.connection.ungrab_key(code, self.root, with)?.check()?;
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
        let ours = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(with("@as []", &ours(&["everyswitch"])), "['everyswitch']");
        assert_eq!(with("['x', 'everyswitch']", &ours(&["everyswitch"])), "['x', 'everyswitch']");
        assert_eq!(with("['x', 'everyswitch', 'everyswitch-f13']", &[]), "['x']");
        assert_eq!(with("['everyswitch']", &[]), "@as []");
        assert_eq!(
            with("['/a/everyswitch/', '/a/other/']", &ours(&["/a/everyswitch-f13/"])),
            "['/a/other/', '/a/everyswitch-f13/']"
        );
    }

    #[test]
    fn keys_for_every_desktop() {
        let keys = |text: &str| text.parse::<Keys>().ok();
        assert_eq!(keys("Ctrl+Alt+K").as_ref().map(for_gtk).as_deref(), Some("<Primary><Alt>k"));
        assert_eq!(keys("Shift+Super+Num5").as_ref().map(for_gtk).as_deref(), Some("<Shift><Super>KP_5"));
        assert_eq!(keys("Ctrl+Alt+K").as_ref().map(for_qt), Some(0x0C00_004B));
        assert_eq!(keys("Ctrl+Alt+Shift+F5").as_ref().map(Keys::id).as_deref(), Some("ctrl-alt-shift-f5"));
        assert_eq!(keys("Ctrl+Alt+F5").as_ref().map(belong_to_linux), Some(true));
        for free in ["Ctrl+Alt+K", "Ctrl+Alt+Shift+F5", "Ctrl+Shift+F5", "Ctrl+Alt+F13"] {
            assert_eq!(keys(free).as_ref().map(belong_to_linux), Some(false), "{free}");
        }
    }
}
