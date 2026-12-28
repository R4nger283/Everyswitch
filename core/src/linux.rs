//! Small helpers around what Linux desktops offer.

pub mod desktop;
pub mod entries;
pub mod keys;
pub mod snapd;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy, connection::Builder};
use zbus::proxy::MethodFlags;

use crate::{Error, Result, t};

fn bus(kept: &'static OnceLock<Connection>, builder: zbus::Result<Builder<'static>>) -> Result<&'static Connection> {
    if let Some(connection) = kept.get() {
        return Ok(connection);
    }
    // Long enough for somebody to type a password.
    let connection = builder?.method_timeout(Duration::from_secs(120)).build()?;
    Ok(kept.get_or_init(|| connection))
}

/// The message bus of the computer: services, power, network.
pub fn system_bus() -> Result<&'static Connection> {
    static BUS: OnceLock<Connection> = OnceLock::new();
    bus(&BUS, Builder::system())
}

/// The message bus of the user: the desktop and its programs.
pub fn session_bus() -> Result<&'static Connection> {
    static BUS: OnceLock<Connection> = OnceLock::new();
    bus(&BUS, Builder::session())
}

/// One object of a service on a bus.
pub fn object<'a>(bus: &Connection, service: &'a str, path: &'a str, interface: &'a str) -> Result<Proxy<'a>> {
    Ok(zbus::blocking::proxy::Builder::new(bus)
        .destination(service)?
        .path(path)?
        .interface(interface)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()?)
}

/// Calls something that may need a password: the desktop asks for it if so.
pub fn ask<B, R>(object: &Proxy<'_>, method: &str, body: &B) -> Result<R>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: for<'d> zbus::zvariant::DynamicDeserialize<'d>,
{
    object.call_with_flags(method, MethodFlags::AllowInteractiveAuth.into(), body)?.ok_or_else(Error::unknown)
}

/// A program that runs without a window, in English, so that its answers can be read.
pub fn quiet(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    command
}

/// What a program writes, or an error with the last line of its complaint.
pub fn output(command: &mut Command) -> Result<String> {
    let done = command.stdin(Stdio::null()).output()?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    let complaint = String::from_utf8_lossy(&done.stderr).trim().lines().last().unwrap_or_default().trim().to_owned();
    // pkexec: the password window was closed, or the password was wrong.
    if matches!(done.status.code(), Some(126 | 127)) && command.get_program() == "pkexec" {
        return Err(Error::cancelled(t!("Administrator approval was not given; nothing changed")));
    }
    Err(if complaint.is_empty() { Error::unknown() } else { Error::new(complaint) })
}

/// Where a program is, if it is installed.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH").unwrap_or_else(|| "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".into());
    std::env::split_paths(&folders).map(|folder| folder.join(name)).find(|path| is_program(path))
}

pub fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

fn folder(variable: &str, otherwise: &str) -> PathBuf {
    let own = std::env::var_os(variable).map(PathBuf::from).filter(|path| path.is_absolute());
    own.unwrap_or_else(|| home().join(otherwise))
}

pub fn config_home() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config")
}

pub fn data_home() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share")
}

pub fn cache_home() -> PathBuf {
    folder("XDG_CACHE_HOME", ".cache")
}

/// Where programs put what belongs to them, the user's own folder first.
pub fn data_folders() -> Vec<PathBuf> {
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|list| !list.is_empty());
    let mut folders = vec![data_home()];
    folders.extend(shared.as_deref().unwrap_or("/usr/local/share:/usr/share").split(':').map(PathBuf::from));
    // A session that doesn't know them yet, because Flatpak or Snap was installed a moment ago.
    for more in [
        data_home().join("flatpak/exports/share"),
        "/var/lib/flatpak/exports/share".into(),
        "/var/lib/snapd/desktop".into(),
        "/usr/share".into(),
    ] {
        if !folders.contains(&more) {
            folders.push(more);
        }
    }
    folders
}

/// The desktops whose settings we know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop {
    Gnome,
    Cinnamon,
    Plasma,
    Other,
}

pub fn desktop() -> Desktop {
    static DESKTOP: OnceLock<Desktop> = OnceLock::new();
    *DESKTOP.get_or_init(|| {
        let names = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
        names
            .split(':')
            .find_map(|name| match name {
                "gnome" | "unity" => Some(Desktop::Gnome),
                "x-cinnamon" | "cinnamon" => Some(Desktop::Cinnamon),
                "kde" => Some(Desktop::Plasma),
                _ => None,
            })
            .unwrap_or(Desktop::Other)
    })
}

/// On Wayland a program can't see the windows of others.
pub fn is_wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE")
        .map_or_else(|_| std::env::var_os("WAYLAND_DISPLAY").is_some(), |kind| kind == "wayland")
}

/// Whether something on this desktop shows the icons that programs put next to the clock.
pub fn has_tray() -> bool {
    let ask = || -> Result<bool> {
        let name = "org.kde.StatusNotifierWatcher";
        Ok(object(session_bus()?, name, "/StatusNotifierWatcher", name)?.get_property("IsStatusNotifierHostRegistered")?)
    };
    ask().unwrap_or(false)
}

/// A small file of the kernel that holds one line.
pub fn line(path: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
}

pub fn number(path: impl AsRef<Path>) -> Option<u64> {
    line(path)?.parse().ok()
}
