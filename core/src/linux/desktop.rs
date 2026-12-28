//! The settings of the desktop: GSettings for GNOME, Cinnamon and GTK programs, small text files for Plasma.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zbus::zvariant::Value;

use super::{find_program, object, output, quiet, session_bus};
use crate::{Error, Result, t};

/// One setting to write.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Change {
    /// A key of GSettings, with the value as `gsettings` writes it.
    Setting { schema: String, key: String, value: String },
    /// A line of a file in `~/.config`. Without a value the line goes away and the default counts.
    Plasma { file: String, group: String, key: String, value: Option<String> },
    /// The colors of the windows in Plasma.
    PlasmaColors { scheme: String },
    /// A switch that Plasma has for every mouse.
    PlasmaMice { property: String, on: bool },
}

type Keys = Arc<HashMap<String, String>>;

type Schemas = HashMap<String, (Instant, Option<Keys>)>;

/// The schemas that were read a moment ago. One look at the settings page asks for the same ones many times.
static READ: LazyLock<Mutex<Schemas>> = LazyLock::new(Mutex::default);

/// All keys of a schema, or `None` if it isn't installed.
fn schema(name: &str) -> Option<Keys> {
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((time, keys)) = read.get(name)
        && time.elapsed() < Duration::from_millis(800)
    {
        return keys.clone();
    }
    let keys = output(quiet("gsettings").args(["list-recursively", name])).ok().map(|text| {
        // `org.gnome.desktop.interface color-scheme 'default'`. A schema with a path is listed without it.
        let pairs = text.lines().filter_map(|line| line.split_once(' ')?.1.split_once(' '));
        Arc::new(pairs.map(|(key, value)| (key.to_owned(), plain(value).to_owned())).collect::<HashMap<_, _>>())
    });
    read.insert(name.to_owned(), (Instant::now(), keys.clone()));
    keys
}

/// `uint32 30` is 30.
fn plain(value: &str) -> &str {
    let value = value.trim();
    match value.split_once(' ') {
        Some(("uint32" | "int64" | "uint64" | "byte" | "double", number)) => number,
        _ => value,
    }
}

/// The value of a setting, as `gsettings` writes it: texts are in single quotes.
pub fn setting(name: &str, key: &str) -> Option<String> {
    schema(name)?.get(key).cloned()
}

fn set(name: &str, key: &str, value: &str) -> Result<()> {
    if setting(name, key).is_none() {
        return Err(Error::new(t!("Your system doesn't offer this")));
    }
    let done = output(quiet("gsettings").args(["set", name, key, value]));
    READ.lock().unwrap_or_else(PoisonError::into_inner).remove(name);
    done.map(drop)
}

/// `kreadconfig6` or, with Plasma 5, `kreadconfig5`.
fn plasma_program(name: &str) -> Option<&'static str> {
    static PROGRAMS: OnceLock<Option<[String; 2]>> = OnceLock::new();
    let programs = PROGRAMS.get_or_init(|| {
        let version = ["6", "5"].into_iter().find(|version| find_program(&format!("kwriteconfig{version}")).is_some())?;
        Some([format!("kreadconfig{version}"), format!("kwriteconfig{version}")])
    });
    programs.as_ref()?.iter().find(|program| program.starts_with(name)).map(String::as_str)
}

/// A line of one of Plasma's files. Groups inside of groups are separated by `/`.
pub fn plasma(file: &str, group: &str, key: &str) -> Option<String> {
    let mut command = quiet(plasma_program("kreadconfig")?);
    command.args(["--file", file]);
    for part in group.split('/') {
        command.args(["--group", part]);
    }
    let value = output(command.args(["--key", key])).ok()?;
    Some(value.trim().to_owned()).filter(|value| !value.is_empty())
}

pub fn has_plasma() -> bool {
    plasma_program("kreadconfig").is_some()
}

fn set_plasma(file: &str, group: &str, key: &str, value: Option<&str>) -> Result<()> {
    let mut command = quiet(plasma_program("kwriteconfig").ok_or_else(|| Error::new(t!("Your system doesn't offer this")))?);
    command.args(["--notify", "--file", file]);
    for part in group.split('/') {
        command.args(["--group", part]);
    }
    command.args(["--key", key]);
    match value {
        Some(value) => command.arg(value),
        None => command.arg("--delete"),
    };
    output(&mut command)?;
    // The window manager reads its file again; if it doesn't listen, the setting counts from the next sign-in.
    if file == "kwinrc" {
        let _ = session_bus()
            .and_then(|bus| Ok(object(bus, "org.kde.KWin", "/KWin", "org.kde.KWin")?.call_method("reconfigure", &())?));
    }
    if file == "kdeglobals" {
        let _ = session_bus().and_then(|bus| {
            Ok(bus.emit_signal(
                None::<&str>,
                "/KGlobalSettings",
                "org.kde.KGlobalSettings",
                "notifyChange",
                &(3i32, 0i32),
            )?)
        });
    }
    Ok(())
}

impl Change {
    pub fn apply(&self) -> Result<()> {
        match self {
            Self::Setting { schema, key, value } => set(schema, key, value),
            Self::Plasma { file, group, key, value } => set_plasma(file, group, key, value.as_deref()),
            Self::PlasmaColors { scheme } => output(quiet("plasma-apply-colorscheme").arg(scheme)).map(drop),
            Self::PlasmaMice { property, on } => mice().iter().try_for_each(|mouse| mouse.set(property, *on)),
        }
    }

    /// The same place with the value it has now.
    pub fn now(&self) -> Option<Self> {
        let mut now = self.clone();
        match &mut now {
            Self::Setting { schema, key, value } => *value = setting(schema, key)?,
            Self::Plasma { file, group, key, value } => *value = plasma(file, group, key),
            Self::PlasmaColors { scheme } => *scheme = plasma_colors()?,
            Self::PlasmaMice { property, on } => *on = mice().first()?.get(property)?,
        }
        Some(now)
    }
}

/// The name of Plasma's color scheme, like "BreezeDark".
pub fn plasma_colors() -> Option<String> {
    plasma("kdeglobals", "General", "ColorScheme").or_else(|| has_plasma().then(|| "BreezeLight".to_owned()))
}

/// A mouse or a touchpad, as Plasma's window manager knows it.
pub struct Pointer(String);

const POINTER: &str = "org.kde.KWin.InputDevice";

/// All mice in Plasma, without touchpads.
pub fn mice() -> Vec<Pointer> {
    let read = || -> Result<Vec<Pointer>> {
        let bus = session_bus()?;
        let names: Vec<String> =
            object(bus, "org.kde.KWin", "/org/kde/KWin/InputDevice", "org.kde.KWin.InputDeviceManager")?
                .get_property("devicesSysNames")?;
        let is_mouse = |pointer: &Pointer| {
            pointer.get::<bool>("pointer") == Some(true) && pointer.get::<bool>("touchpad") != Some(true)
        };
        Ok(names.into_iter().map(|name| Pointer(format!("/org/kde/KWin/InputDevice/{name}"))).filter(is_mouse).collect())
    };
    read().unwrap_or_default()
}

impl Pointer {
    pub fn get<T>(&self, property: &str) -> Option<T>
    where
        T: TryFrom<zbus::zvariant::OwnedValue>,
        T::Error: Into<zbus::Error>,
    {
        object(session_bus().ok()?, "org.kde.KWin", &self.0, POINTER).ok()?.get_property(property).ok()
    }

    pub fn set<'v>(&self, property: &str, value: impl Into<Value<'v>>) -> Result<()> {
        let value: Value<'v> = value.into();
        let properties = object(session_bus()?, "org.kde.KWin", &self.0, "org.freedesktop.DBus.Properties")?;
        properties.call_method("Set", &(POINTER, property, value))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lose_their_type() {
        assert_eq!(
            ["uint32 30", "'prefer-dark'", "true", "['a', 'b']", " 0.25 "].map(plain),
            ["30", "'prefer-dark'", "true", "['a', 'b']", "0.25"]
        );
    }
}
