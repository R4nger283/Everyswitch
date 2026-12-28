//! GNOME and Cinnamon keep their settings in GSettings, Plasma in small text files. Every desktop has a list of its
//! own; what a version doesn't have yet or any more is left out.

use std::path::Path;

use super::{Row, Tweak};
use crate::linux::desktop::{Change, has_plasma, mice, plasma, plasma_colors, setting};
use crate::linux::{self, Desktop, data_folders};
use crate::operation::{Action, Own};
use crate::t;

/// Where a setting is kept and what its values are.
pub enum Kept {
    /// The same key in one or more places of GSettings, with the texts for off and on or for each option.
    /// `otherwise` is what every other text means.
    Settings {
        places: &'static [(&'static str, &'static str)],
        values: &'static [&'static str],
        otherwise: u32,
    },
    /// A line in one of Plasma's files. `otherwise` counts when it is missing.
    Plasma {
        file: &'static str,
        group: &'static str,
        key: &'static str,
        values: &'static [&'static str],
        otherwise: u32,
    },
    /// A switch that every mouse in Plasma has for itself, and what it is when our setting is on.
    Mice {
        property: &'static str,
        on: bool,
    },
    /// GNOME only shows the button that closes a window, unless told otherwise.
    WindowButtons,
    Dark,
}

const BUTTONS: (&str, &str) = ("org.gnome.desktop.wm.preferences", "button-layout");

impl Kept {
    pub fn needs_admin(&self) -> bool {
        false
    }

    /// How many values there are, if the number isn't always two.
    #[cfg(test)]
    pub fn count(&self) -> Option<usize> {
        match self {
            Self::Settings { values, .. } | Self::Plasma { values, .. } => Some(values.len()),
            _ => None,
        }
    }

    pub fn read(&self) -> Option<u32> {
        let place = |values: &[&str], now: Option<String>, otherwise: u32| {
            now.and_then(|now| values.iter().position(|value| *value == now)).map_or(otherwise, |at| at as u32)
        };
        match self {
            Self::Settings { places, values, otherwise } => {
                let now = places.iter().find_map(|(schema, key)| setting(schema, key))?;
                Some(place(values, Some(now), *otherwise))
            }
            Self::Plasma { file, group, key, values, otherwise } => {
                has_plasma().then(|| place(values, plasma(file, group, key), *otherwise))
            }
            Self::Mice { property, on } => mice().first()?.get::<bool>(property).map(|now| u32::from(now == *on)),
            Self::WindowButtons => setting(BUTTONS.0, BUTTONS.1).map(|layout| u32::from(layout.contains("minimize"))),
            Self::Dark => dark_now().map(u32::from),
        }
    }

    /// The change that brings the setting to `value`.
    pub fn action(&self, value: u32) -> Action {
        let pick = |values: &[&str]| (*values.get(value as usize).or(values.last()).unwrap_or(&"")).to_owned();
        let write = |(schema, key): (&str, &str), value: String| Change::Setting {
            schema: schema.to_owned(),
            key: key.to_owned(),
            value,
        };
        let changes = match self {
            // Not every version has the key in all places.
            Self::Settings { places, values, .. } => places
                .iter()
                .filter(|(schema, key)| setting(schema, key).is_some())
                .map(|place| write(*place, pick(values)))
                .collect(),
            Self::Plasma { file, group, key, values, .. } => {
                vec![Change::Plasma {
                    file: (*file).to_owned(),
                    group: (*group).to_owned(),
                    key: (*key).to_owned(),
                    value: Some(pick(values)),
                }]
            }
            Self::Mice { property, on } => {
                vec![Change::PlasmaMice { property: (*property).to_owned(), on: (value != 0) == *on }]
            }
            Self::WindowButtons => vec![write(
                BUTTONS,
                if value != 0 { "'appmenu:minimize,maximize,close'" } else { "'appmenu:close'" }.to_owned(),
            )],
            Self::Dark => dark_changes(value != 0),
        };
        Action::Own(Own::Desktop { changes })
    }
}

/// A switch in GSettings that is `true` when it is on.
const fn switch(places: &'static [(&'static str, &'static str)]) -> Kept {
    Kept::Settings { places, values: &["false", "true"], otherwise: 0 }
}

/// The other way around.
const fn opposite(places: &'static [(&'static str, &'static str)]) -> Kept {
    Kept::Settings { places, values: &["true", "false"], otherwise: 1 }
}

const fn line(
    file: &'static str,
    group: &'static str,
    key: &'static str,
    values: &'static [&'static str],
    otherwise: u32,
) -> Kept {
    Kept::Plasma { file, group, key, values, otherwise }
}

pub fn all() -> Vec<Tweak> {
    match linux::desktop() {
        Desktop::Gnome => gnome(),
        Desktop::Cinnamon => cinnamon(),
        Desktop::Plasma => plasma_settings(),
        Desktop::Other => Vec::new(),
    }
}

const INTERFACE: &str = "org.gnome.desktop.interface";
const DOCK: &str = "org.gnome.shell.extensions.dash-to-dock";
const PRIVACY: &str = "org.gnome.desktop.privacy";
const MOUSE: &str = "org.gnome.desktop.peripherals.mouse";
const TOUCHPAD: &str = "org.gnome.desktop.peripherals.touchpad";

fn gnome() -> Vec<Tweak> {
    let (look, bar, files) = (t!("Appearance"), t!("Top bar and dock"), t!("Files"));
    let (windows, input, notices, privacy) =
        (t!("Windows"), t!("Mouse and keyboard"), t!("Notifications and sounds"), t!("Privacy"));
    let new = Tweak::new;
    vec![
        new("darkTheme", &look, t!("Dark theme"), Kept::Dark),
        new(
            "nightLight",
            &look,
            t!("Night light"),
            switch(&[("org.gnome.settings-daemon.plugins.color", "night-light-enabled")]),
        )
        .about(t!("Warmer colors in the evening")),
        new("animations", &look, t!("Animations"), switch(&[(INTERFACE, "enable-animations")]))
            .about(t!("Window opening and transition effects")),
        new("clockSeconds", &bar, t!("Seconds on the clock"), switch(&[(INTERFACE, "clock-show-seconds")])),
        new("clockWeekday", &bar, t!("Weekday next to the clock"), switch(&[(INTERFACE, "clock-show-weekday")])),
        new("batteryPercentage", &bar, t!("Battery percentage"), switch(&[(INTERFACE, "show-battery-percentage")])),
        new("hotCorner", &bar, t!("Hot corner"), switch(&[(INTERFACE, "enable-hot-corners")]))
            .about(t!("Pushing the pointer into the top left corner opens the overview")),
        new(
            "dockPosition",
            &bar,
            t!("Where the dock is"),
            Kept::Settings { places: &[(DOCK, "dock-position")], values: &["'LEFT'", "'BOTTOM'", "'RIGHT'"], otherwise: 0 },
        )
        .options([t!("Left"), t!("Bottom"), t!("Right")]),
        new("dockAutoHide", &bar, t!("Hide the dock automatically"), opposite(&[(DOCK, "dock-fixed")])),
        new(
            "dockMinimize",
            &bar,
            t!("A click on a dock icon minimizes the window"),
            Kept::Settings {
                places: &[(DOCK, "click-action")],
                values: &["'focus-or-previews'", "'minimize'"],
                otherwise: 0,
            },
        ),
        new(
            "hiddenFiles",
            &files,
            t!("Show hidden files"),
            switch(&[("org.gtk.gtk4.Settings.FileChooser", "show-hidden"), ("org.gtk.Settings.FileChooser", "show-hidden")]),
        ),
        new(
            "foldersFirst",
            &files,
            t!("Folders before files"),
            switch(&[
                ("org.gtk.gtk4.Settings.FileChooser", "sort-directories-first"),
                ("org.gtk.Settings.FileChooser", "sort-directories-first"),
            ]),
        ),
        new(
            "deleteForever",
            &files,
            t!("\"Delete permanently\" on right-click"),
            switch(&[("org.gnome.nautilus.preferences", "show-delete-permanently")]),
        )
        .about(t!("Skips the trash")),
        new("windowButtons", &windows, t!("Minimize and maximize buttons"), Kept::WindowButtons),
        new(
            "centerWindows",
            &windows,
            t!("New windows open in the middle"),
            switch(&[("org.gnome.mutter", "center-new-windows")]),
        ),
        new("snapWindows", &windows, t!("Windows snap to the edges"), switch(&[("org.gnome.mutter", "edge-tiling")])),
        new(
            "mouseAcceleration",
            &input,
            t!("Mouse acceleration"),
            Kept::Settings { places: &[(MOUSE, "accel-profile")], values: &["'flat'", "'default'"], otherwise: 1 },
        )
        .about(t!("When off, the pointer follows your hand one to one; shooter players keep it off")),
        new("mouseNaturalScroll", &input, t!("Natural scrolling with the mouse"), switch(&[(MOUSE, "natural-scroll")]))
            .about(t!("The page moves the way your finger does, like on a phone")),
        new("tapToClick", &input, t!("Tap the touchpad to click"), switch(&[(TOUCHPAD, "tap-to-click")])),
        new(
            "touchpadNaturalScroll",
            &input,
            t!("Natural scrolling with the touchpad"),
            switch(&[(TOUCHPAD, "natural-scroll")]),
        ),
        new("middleClickPaste", &input, t!("Paste with a middle click"), switch(&[(INTERFACE, "gtk-enable-primary-paste")])),
        new("notifications", &notices, t!("Notifications"), switch(&[("org.gnome.desktop.notifications", "show-banners")])),
        new(
            "lockNotifications",
            &notices,
            t!("Notifications on the lock screen"),
            switch(&[("org.gnome.desktop.notifications", "show-in-lock-screen")]),
        ),
        new("eventSounds", &notices, t!("System sounds"), switch(&[("org.gnome.desktop.sound", "event-sounds")])),
        new("camera", &privacy, t!("Let apps use the camera"), opposite(&[(PRIVACY, "disable-camera")]))
            .about(t!("Only Flatpak apps ask for it")),
        new("microphone", &privacy, t!("Let apps use the microphone"), opposite(&[(PRIVACY, "disable-microphone")]))
            .about(t!("Only Flatpak apps ask for it")),
        new("location", &privacy, t!("Let apps know where you are"), switch(&[("org.gnome.system.location", "enabled")])),
        new("recentFiles", &privacy, t!("Remember recently used files"), switch(&[(PRIVACY, "remember-recent-files")])),
        new("emptyTrash", &privacy, t!("Empty the trash by itself"), switch(&[(PRIVACY, "remove-old-trash-files")]))
            .about(t!("What has been in it for a month")),
        new(
            "lockScreen",
            &privacy,
            t!("Lock the screen when it turns off"),
            switch(&[("org.gnome.desktop.screensaver", "lock-enabled")]),
        ),
    ]
}

const CINNAMON: &str = "org.cinnamon.desktop.interface";
const CINNAMON_MOUSE: &str = "org.cinnamon.desktop.peripherals.mouse";
const CINNAMON_TOUCHPAD: &str = "org.cinnamon.desktop.peripherals.touchpad";

fn cinnamon() -> Vec<Tweak> {
    let (look, files, input) = (t!("Appearance"), t!("Files"), t!("Mouse and keyboard"));
    let (notices, privacy) = (t!("Notifications and sounds"), t!("Privacy"));
    let new = Tweak::new;
    vec![
        new("darkTheme", &look, t!("Dark theme"), Kept::Dark),
        new(
            "nightLight",
            &look,
            t!("Night light"),
            switch(&[("org.cinnamon.settings-daemon.plugins.color", "night-light-enabled")]),
        )
        .about(t!("Warmer colors in the evening")),
        new(
            "animations",
            &look,
            t!("Animations"),
            switch(&[("org.cinnamon", "desktop-effects-workspace"), ("org.cinnamon", "desktop-effects")]),
        )
        .about(t!("Window opening and transition effects")),
        new("clockSeconds", &look, t!("Seconds on the clock"), switch(&[(CINNAMON, "clock-show-seconds")])),
        new("hiddenFiles", &files, t!("Show hidden files"), switch(&[("org.nemo.preferences", "show-hidden-files")])),
        new(
            "foldersFirst",
            &files,
            t!("Folders before files"),
            switch(&[("org.nemo.preferences", "sort-directories-first")]),
        ),
        new(
            "mouseAcceleration",
            &input,
            t!("Mouse acceleration"),
            Kept::Settings { places: &[(CINNAMON_MOUSE, "accel-profile")], values: &["'flat'", "'default'"], otherwise: 1 },
        )
        .about(t!("When off, the pointer follows your hand one to one; shooter players keep it off")),
        new(
            "mouseNaturalScroll",
            &input,
            t!("Natural scrolling with the mouse"),
            switch(&[(CINNAMON_MOUSE, "natural-scroll")]),
        )
        .about(t!("The page moves the way your finger does, like on a phone")),
        new("tapToClick", &input, t!("Tap the touchpad to click"), switch(&[(CINNAMON_TOUCHPAD, "tap-to-click")])),
        new(
            "notifications",
            &notices,
            t!("Notifications"),
            switch(&[("org.cinnamon.desktop.notifications", "display-notifications")]),
        ),
        new("eventSounds", &notices, t!("System sounds"), switch(&[("org.cinnamon.desktop.sound", "event-sounds")])),
        new(
            "recentFiles",
            &privacy,
            t!("Remember recently used files"),
            switch(&[("org.cinnamon.desktop.privacy", "remember-recent-files")]),
        ),
        new(
            "lockScreen",
            &privacy,
            t!("Lock the screen when it turns off"),
            switch(&[("org.cinnamon.desktop.screensaver", "lock-enabled")]),
        ),
    ]
}

fn plasma_settings() -> Vec<Tweak> {
    const SWITCH: &[&str] = &["false", "true"];
    let (look, windows, input) = (t!("Appearance"), t!("Windows"), t!("Mouse and keyboard"));
    let (files, session) = (t!("Files"), t!("Startup and shutdown"));
    let new = Tweak::new;
    vec![
        new("darkTheme", &look, t!("Dark theme"), Kept::Dark),
        new("nightLight", &look, t!("Night light"), line("kwinrc", "NightColor", "Active", SWITCH, 0))
            .about(t!("Warmer colors in the evening")),
        new("animations", &look, t!("Animations"), line("kdeglobals", "KDE", "AnimationDurationFactor", &["0", "1"], 1))
            .about(t!("Window opening and transition effects")),
        new(
            "snapWindows",
            &windows,
            t!("Windows snap to the edges"),
            line("kwinrc", "Windows", "ElectricBorderTiling", SWITCH, 1),
        ),
        new(
            "mouseAcceleration",
            &input,
            t!("Mouse acceleration"),
            Kept::Mice { property: "pointerAccelerationProfileFlat", on: false },
        )
        .about(t!("When off, the pointer follows your hand one to one; shooter players keep it off")),
        new(
            "mouseNaturalScroll",
            &input,
            t!("Natural scrolling with the mouse"),
            Kept::Mice { property: "naturalScroll", on: true },
        )
        .about(t!("The page moves the way your finger does, like on a phone")),
        new(
            "middleClickPaste",
            &input,
            t!("Paste with a middle click"),
            line("kwinrc", "Wayland", "EnablePrimarySelection", SWITCH, 1),
        ),
        new(
            "singleClick",
            &files,
            t!("Open files with one click"),
            line("kdeglobals", "KDE", "SingleClick", SWITCH, u32::from(linux::find_program("kwriteconfig6").is_none())),
        ),
        new(
            "restoreSession",
            &session,
            t!("Reopen the programs after signing in"),
            line("ksmserverrc", "General", "loginMode", &["emptySession", "restorePreviousLogout"], 1),
        ),
        new(
            "confirmLogout",
            &session,
            t!("Ask before shutting down"),
            line("ksmserverrc", "General", "confirmLogout", SWITCH, 1),
        ),
        new(
            "lockScreen",
            &session,
            t!("Lock the screen after a while"),
            line("kscreenlockerrc", "Daemon", "Autolock", SWITCH, 1),
        ),
    ]
}

/// What this version or this computer doesn't have isn't shown.
pub fn is_offered(row: &Row) -> bool {
    let has = |what: &str| match what {
        "touchpad" => {
            std::fs::read_to_string("/proc/bus/input/devices").is_ok_and(|text| text.to_lowercase().contains("touchpad"))
        }
        _ => std::fs::read_dir("/sys/class/power_supply")
            .is_ok_and(|list| list.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("BAT"))),
    };
    match row.id {
        _ if row.value.is_none() => false,
        "tapToClick" | "touchpadNaturalScroll" => has("touchpad"),
        "batteryPercentage" => has("battery"),
        // Only does something on Wayland.
        "middleClickPaste" => linux::desktop() != Desktop::Plasma || linux::is_wayland(),
        _ => true,
    }
}

// ---- the dark theme ------------------------------------------------------------------------

/// The key that programs ask for the dark theme, and the key with the name of the theme.
fn theme_keys() -> [(&'static str, &'static str); 2] {
    if linux::desktop() == Desktop::Cinnamon {
        [("org.x.apps.portal", "color-scheme"), (CINNAMON, "gtk-theme")]
    } else {
        [(INTERFACE, "color-scheme"), (INTERFACE, "gtk-theme")]
    }
}

fn dark_now() -> Option<bool> {
    if linux::desktop() == Desktop::Plasma {
        // The color behind the text tells it for every scheme, whatever its name is.
        let color = plasma("kdeglobals", "Colors:Window", "BackgroundNormal");
        let parts: Vec<u32> =
            color.iter().flat_map(|color| color.split(',')).filter_map(|part| part.trim().parse().ok()).collect();
        return if parts.len() >= 3 {
            Some(parts[..3].iter().sum::<u32>() < 384)
        } else {
            plasma_colors().map(|name| name.to_lowercase().contains("dark"))
        };
    }
    let [scheme, theme] = theme_keys().map(|(schema, key)| setting(schema, key));
    match (scheme, theme) {
        (None, None) => None,
        (Some(scheme), _) if scheme != "'default'" => Some(scheme == "'prefer-dark'"),
        (_, theme) => Some(theme.is_some_and(|theme| theme.to_lowercase().contains("-dark"))),
    }
}

pub fn is_dark() -> bool {
    dark_now() == Some(true)
}

fn dark_changes(on: bool) -> Vec<Change> {
    if linux::desktop() == Desktop::Plasma {
        return vec![Change::PlasmaColors { scheme: if on { "BreezeDark" } else { "BreezeLight" }.to_owned() }];
    }
    let [scheme, theme] = theme_keys();
    let write = |(schema, key): (&str, &str), value: &str| Change::Setting {
        schema: schema.to_owned(),
        key: key.to_owned(),
        value: format!("'{value}'"),
    };
    let mut changes = Vec::new();
    if setting(scheme.0, scheme.1).is_some() {
        changes.push(write(scheme, if on { "prefer-dark" } else { "default" }));
    }
    // Older programs only look at the name of the theme, and most themes have a dark twin.
    let now = setting(theme.0, theme.1).unwrap_or_default();
    if let Some(twin) = twin(now.trim_matches('\''), on, is_theme) {
        changes.push(write(theme, &twin));
    }
    changes
}

fn is_theme(name: &str) -> bool {
    let mut folders = data_folders().into_iter().map(|folder| folder.join("themes")).chain([linux::home().join(".themes")]);
    // GTK brings this one itself.
    name == "Adwaita" || folders.any(|folder| Path::new(&folder).join(name).is_dir())
}

/// "Yaru-blue" and "Yaru-blue-dark", "Mint-Y-Aqua" and "Mint-Y-Dark-Aqua".
fn twin(name: &str, dark: bool, exists: impl Fn(&str) -> bool) -> Option<String> {
    let is_dark = name.to_lowercase().contains("-dark");
    if is_dark == dark || name.is_empty() {
        return None;
    }
    let names: Vec<String> = if dark {
        let inside = name.match_indices('-').map(|(at, _)| format!("{}-Dark{}", &name[..at], &name[at..]));
        [format!("{name}-dark"), format!("{name}-Dark")]
            .into_iter()
            .chain(inside.collect::<Vec<_>>().into_iter().rev())
            .collect()
    } else {
        ["-darker", "-Darker", "-dark", "-Dark"]
            .iter()
            .filter(|part| name.contains(**part))
            .map(|part| name.replacen(part, "", 1))
            .collect()
    };
    names.into_iter().find(|name| exists(name))
}

pub fn dark_theme(on: bool) -> Vec<Action> {
    vec![Kept::Dark.action(on.into())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_desktop_has_a_sound_list() {
        for list in [gnome(), cinnamon(), plasma_settings()] {
            for (i, tweak) in list.iter().enumerate() {
                assert!(list[..i].iter().all(|other| other.id != tweak.id), "{} twice", tweak.id);
                let count = tweak.options.len().max(2);
                assert!(tweak.kept.count().is_none_or(|values| values == count), "{}", tweak.id);
            }
        }
    }

    #[test]
    fn themes_have_twins() {
        let known = [
            "Yaru",
            "Yaru-dark",
            "Yaru-blue",
            "Yaru-blue-dark",
            "Mint-Y-Aqua",
            "Mint-Y-Dark-Aqua",
            "Mint-Y",
            "Mint-Y-Dark",
            "Alone",
        ];
        let twin = |name, dark| twin(name, dark, |name| known.contains(&name)).unwrap_or_default();
        assert_eq!(
            [twin("Yaru", true), twin("Yaru-blue", true), twin("Mint-Y-Aqua", true), twin("Mint-Y", true)],
            ["Yaru-dark", "Yaru-blue-dark", "Mint-Y-Dark-Aqua", "Mint-Y-Dark"]
        );
        assert_eq!([twin("Yaru-dark", false), twin("Mint-Y-Dark-Aqua", false)], ["Yaru", "Mint-Y-Aqua"]);
        assert_eq!([twin("Alone", true), twin("Yaru-dark", true), twin("Yaru", false)], ["", "", ""]);
    }
}
