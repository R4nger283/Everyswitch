//! Windows on X11, through the hints that every window manager understands. On Wayland no program can see the windows
//! of others, so there the list stays empty.

use std::sync::OnceLock;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{Atom, AtomEnum, ClientMessageEvent, ConnectionExt, EventMask};
use x11rb::rust_connection::RustConnection;

use super::Window;
use crate::{Error, Result, error, linux, processes};

struct Screen {
    connection: RustConnection,
    root: u32,
}

fn screen() -> Option<&'static Screen> {
    static SCREEN: OnceLock<Option<Screen>> = OnceLock::new();
    let open = || {
        if linux::is_wayland() {
            return None;
        }
        let (connection, number) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots.get(number)?.root;
        Some(Screen { connection, root })
    };
    SCREEN.get_or_init(open).as_ref()
}

/// Whether this desktop lets us see the windows at all.
pub fn are_visible() -> bool {
    screen().is_some()
}

impl Screen {
    fn atom(&self, name: &str) -> Atom {
        self.connection
            .intern_atom(false, name.as_bytes())
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map_or(0, |reply| reply.atom)
    }

    fn numbers(&self, window: u32, name: &str) -> Vec<u32> {
        let reply = self
            .connection
            .get_property(false, window, self.atom(name), AtomEnum::ANY, 0, 4096)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        reply.and_then(|reply| reply.value32().map(Iterator::collect)).unwrap_or_default()
    }

    fn text(&self, window: u32, name: &str) -> Option<String> {
        let reply =
            self.connection.get_property(false, window, self.atom(name), AtomEnum::ANY, 0, 1024).ok()?.reply().ok()?;
        Some(String::from_utf8_lossy(&reply.value).trim_matches('\0').trim().to_owned()).filter(|text| !text.is_empty())
    }

    /// Asks the window manager for something.
    fn ask(&self, window: u32, what: &str, data: [u32; 5]) -> Result<()> {
        let message = ClientMessageEvent::new(32, window, self.atom(what), data);
        let done = self
            .connection
            .send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, message)
            .is_ok()
            && self.connection.flush().is_ok();
        if done { Ok(()) } else { Err(Error::unknown()) }
    }

    fn read(&self, window: u32) -> Option<Window> {
        let kinds = self.numbers(window, "_NET_WM_WINDOW_TYPE");
        let states = self.numbers(window, "_NET_WM_STATE");
        if ["DESKTOP", "DOCK", "SPLASH", "NOTIFICATION"]
            .iter()
            .any(|kind| kinds.contains(&self.atom(&format!("_NET_WM_WINDOW_TYPE_{kind}"))))
            || states.contains(&self.atom("_NET_WM_STATE_SKIP_TASKBAR"))
        {
            return None;
        }
        let pid = *self.numbers(window, "_NET_WM_PID").first()?;
        Some(Window {
            handle: window as isize,
            pid,
            title: self.text(window, "_NET_WM_NAME").or_else(|| self.text(window, "WM_NAME"))?,
            path: processes::path_of(pid),
            minimized: states.contains(&self.atom("_NET_WM_STATE_HIDDEN")),
            topmost: states.contains(&self.atom("_NET_WM_STATE_ABOVE")),
        })
    }
}

pub fn list() -> Vec<Window> {
    let Some(screen) = screen() else { return Vec::new() };
    // The last one used is at the end.
    screen
        .numbers(screen.root, "_NET_CLIENT_LIST_STACKING")
        .into_iter()
        .rev()
        .filter_map(|window| screen.read(window))
        .collect()
}

/// We ask as a pager would, not as a program that pushes itself to the front.
const PAGER: u32 = 2;

fn ask(handle: isize, what: &str, data: [u32; 5]) -> Result<()> {
    screen().ok_or_else(|| Error::system(error::NOT_FOUND))?.ask(handle as u32, what, data)
}

pub fn bring_to_front(handle: isize) {
    let _ = ask(handle, "_NET_ACTIVE_WINDOW", [PAGER, 0, 0, 0, 0]);
}

pub fn minimize(handle: isize) {
    const ICONIC: u32 = 3;
    let _ = ask(handle, "WM_CHANGE_STATE", [ICONIC, 0, 0, 0, 0]);
}

pub fn close(handle: isize) -> Result<()> {
    ask(handle, "_NET_CLOSE_WINDOW", [0, PAGER, 0, 0, 0])
}

pub fn set_topmost(handle: isize, topmost: bool) -> Result<()> {
    let above = screen().map_or(0, |screen| screen.atom("_NET_WM_STATE_ABOVE"));
    ask(handle, "_NET_WM_STATE", [topmost.into(), above, 0, PAGER, 0])
}
