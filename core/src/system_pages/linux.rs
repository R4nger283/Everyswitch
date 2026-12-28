//! The settings window of the desktop, and the tools that are installed.

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use super::Page;
use crate::command_box::more;
use crate::error::NOT_FOUND;
use crate::linux::{Desktop, desktop, entries, find_program, output, quiet};
use crate::{Error, Result, apps, t};

/// Programs with a window of their own start like this instead of with the name of a settings page.
const TOOL: &str = "program:";

/// The names a page has in the three desktops. Where there are several, they come from different versions.
struct Names {
    gnome: &'static [&'static str],
    plasma: &'static [&'static str],
    cinnamon: &'static [&'static str],
}

pub fn all() -> Vec<Page> {
    let mut pages = Vec::new();
    let mut add = |name: String,
                   display: bool,
                   gnome: &'static [&'static str],
                   plasma: &'static [&'static str],
                   cinnamon: &'static [&'static str]| {
        if let Some(target) = target(&Names { gnome, plasma, cinnamon }) {
            pages.push(Page { target, keywords: more(&name), name, display });
        }
    };
    add(t!("Bluetooth and devices"), false, &["bluetooth"], &["kcm_bluetooth"], &["bluetooth"]);
    add(t!("Printers"), false, &["printers"], &["kcm_printer_manager"], &["printers"]);
    add(t!("Wi-Fi"), false, &["wifi"], &["kcm_networkmanagement"], &["network"]);
    add(t!("Network connections"), false, &["network"], &[], &[]);
    add(t!("Night light"), true, &[], &["kcm_nightlight", "kcm_nightcolor"], &["nightlight"]);
    add(t!("Display scale and arrangement"), true, &["display"], &["kcm_kscreen"], &["display"]);
    add(t!("Volume and device per app"), false, &["sound"], &["kcm_pulseaudio"], &["sound"]);
    add(t!("Wallpaper"), false, &["background"], &["kcm_wallpaper"], &["backgrounds"]);
    add(t!("Colors"), false, &["ubuntu"], &["kcm_colors"], &["themes"]);
    add(t!("Default apps"), false, &["applications", "default-apps"], &["kcm_componentchooser"], &["default"]);
    add(t!("Notifications"), false, &["notifications"], &["kcm_notifications"], &["notifications"]);
    add(t!("Lock screen"), false, &["lock", "privacy"], &["kcm_screenlocker"], &["screensaver"]);
    add(t!("Accounts"), false, &["user-accounts", "system"], &["kcm_users"], &["user"]);
    add(t!("Date and time"), false, &["datetime", "system"], &["kcm_clock"], &["calendar"]);
    add(t!("Language and keyboard layout"), false, &["region", "system"], &["kcm_regionandlang"], &["keyboard"]);
    add(t!("Keyboard shortcuts"), false, &["keyboard"], &["kcm_keys"], &["keyboard"]);
    add(t!("Mouse properties"), false, &["mouse"], &["kcm_mouse"], &["mouse"]);
    add(t!("Accessibility"), false, &["universal-access"], &["kcm_access"], &["accessibility"]);
    add(t!("About this PC"), false, &["info-overview", "about", "system"], &["kcm_about-distro"], &["info"]);
    // These have names of their own, in the language of the desktop.
    for ids in TOOLS {
        if let Some(entry) = ids.iter().find_map(|id| entries::find(id)).filter(|entry| entry.for_us && !entry.hidden) {
            pages.push(Page {
                target: format!("{TOOL}{}", entry.id),
                name: entry.name,
                keywords: entry.keywords,
                display: false,
            });
        }
    }
    let mut seen = HashSet::new();
    pages.retain(|page| seen.insert(page.target.clone()));
    pages
}

/// Each tool under the names it has had.
const TOOLS: &[&[&str]] = &[
    &["update-manager", "mintupdate", "org.kde.discover"],
    &["software-properties-drivers", "mintdrivers"],
    &["software-properties-gtk", "mintsources", "software-properties-qt"],
    &["org.gnome.DiskUtility", "gnome-disks", "org.kde.partitionmanager"],
    &["org.gnome.baobab"],
    &["org.gnome.Logs", "org.kde.ksystemlog"],
    &["org.gnome.SystemMonitor", "gnome-system-monitor", "org.kde.plasma-systemmonitor"],
    &["org.gnome.tweaks"],
    &["org.gnome.Shell.Extensions", "org.gnome.Extensions"],
    &["ca.desrt.dconf-editor"],
    &["nm-connection-editor"],
    &["org.kde.kinfocenter"],
    &["gufw"],
    &["timeshift-gtk"],
];

/// How to open the page here, if it exists.
fn target(names: &Names) -> Option<String> {
    match desktop() {
        Desktop::Gnome => names.gnome.iter().find(|name| panels().contains(**name)).map(|name| (*name).to_owned()),
        Desktop::Plasma => names.plasma.iter().find(|name| has_module(name)).map(|name| (*name).to_owned()),
        Desktop::Cinnamon => {
            let is_there = |name: &&&str| {
                Path::new("/usr/share/cinnamon/cinnamon-settings/modules").join(format!("cs_{name}.py")).exists()
            };
            names.cinnamon.iter().find(is_there).map(|name| (*name).to_owned())
        }
        Desktop::Other => None,
    }
}

/// The pages that the settings of GNOME have in this version.
fn panels() -> &'static HashSet<String> {
    static PANELS: OnceLock<HashSet<String>> = OnceLock::new();
    PANELS.get_or_init(|| {
        let text = output(quiet("gnome-control-center").arg("--list")).unwrap_or_default();
        text.lines().filter(|line| line.starts_with(char::is_whitespace)).map(|line| line.trim().to_owned()).collect()
    })
}

/// A page of Plasma's settings is a plugin of Qt.
fn has_module(name: &str) -> bool {
    static FOLDERS: OnceLock<Vec<std::path::PathBuf>> = OnceLock::new();
    let folders = FOLDERS.get_or_init(|| {
        let libraries = ["/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/usr/lib64", "/usr/lib"];
        let plugins = libraries.iter().flat_map(|library| {
            ["qt6/plugins", "qt5/plugins", "plugins"]
                .map(|kind| Path::new(library).join(kind).join("plasma/kcms/systemsettings"))
        });
        plugins.filter(|folder| folder.is_dir()).collect()
    });
    folders.iter().any(|folder| folder.join(format!("{name}.so")).exists())
}

pub fn open(target: &str) -> Result<()> {
    if !all().iter().any(|page| page.target == target) {
        return Err(Error::system(NOT_FOUND));
    }
    if let Some(id) = target.strip_prefix(TOOL) {
        return apps::open(id);
    }
    let program = match desktop() {
        Desktop::Plasma if find_program("systemsettings").is_none() => "systemsettings5",
        Desktop::Plasma => "systemsettings",
        Desktop::Cinnamon => "cinnamon-settings",
        _ => "gnome-control-center",
    };
    apps::start(&[program.to_owned(), target.to_owned()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_its_own_target() {
        let pages = all();
        for (i, page) in pages.iter().enumerate() {
            assert!(pages[..i].iter().all(|other| other.target != page.target), "{} twice", page.target);
        }
        assert!(open("rm -rf").is_err());
    }
}
