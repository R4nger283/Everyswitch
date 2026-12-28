//! udev knows every device and gives most of them a name that people understand.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{Device, sorted};
use crate::linux::{line, number, output, quiet};
use crate::{Error, Result, display, error, t};

const USB: &str = "/sys/bus/usb/devices";

type Facts = HashMap<String, String>;

/// Everything udev has written down, one map for each device. `path` is its folder below `/sys`.
fn database() -> Vec<Facts> {
    parse(&output(quiet("udevadm").args(["info", "--export-db"])).unwrap_or_default())
}

fn parse(text: &str) -> Vec<Facts> {
    let block = |block: &str| {
        let mut facts = Facts::new();
        for line in block.lines() {
            match line.split_once(": ") {
                Some(("P", path)) => drop(facts.insert("path".to_owned(), path.to_owned())),
                Some(("E", fact)) => facts
                    .extend(fact.split_once('=').map(|(key, value)| (key.to_owned(), value.trim_matches('"').to_owned()))),
                _ => {}
            }
        }
        facts
    };
    text.split("\n\n").map(block).filter(|facts| facts.contains_key("path")).collect()
}

/// What a USB device is, from the kinds of its interfaces like `:0e0100:0e0200:`, and whether it may be turned off.
fn kind_of_usb(interfaces: &str) -> Option<(String, bool)> {
    let has = |kind: &str| interfaces.split(':').any(|interface| interface.starts_with(kind));
    Some(if has("0e") {
        (t!("Camera"), true)
    } else if has("e00101") {
        (t!("Bluetooth"), true)
    } else if has("07") {
        (t!("Printer"), true)
    } else if has("06") || has("ff4201") {
        (t!("Phone and portable"), true)
    } else if has("03") {
        // A headset with keys on it is one of these too. Without a keyboard nobody could undo it.
        return None;
    } else if has("01") {
        (t!("Speakers and microphone"), true)
    } else {
        return None;
    })
}

fn plain(name: &str) -> String {
    name.replace('_', " ").replace(r"\x20", " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn list() -> Result<Vec<Device>> {
    let mut devices = Vec::new();
    let mut add = |id: String, name: String, group: String, enabled: bool, can_disable: bool| {
        let name = if name.is_empty() { t!("Unnamed device") } else { name };
        devices.push(Device { id, name, group, enabled, problem: None, can_disable });
    };
    for facts in database() {
        let fact = |key: &str| facts.get(key).map(String::as_str).unwrap_or_default();
        let folder = Path::new("/sys").join(fact("path").trim_start_matches('/'));
        let place = folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let known = || [fact("ID_VENDOR_FROM_DATABASE"), fact("ID_MODEL_FROM_DATABASE")].join(" ").trim().to_owned();
        match (fact("SUBSYSTEM"), fact("DEVTYPE")) {
            ("usb", "usb_device") => {
                let Some((group, can_disable)) = kind_of_usb(fact("ID_USB_INTERFACES")) else { continue };
                let name = line(folder.join("product"))
                    .unwrap_or_else(|| if fact("ID_MODEL").is_empty() { known() } else { plain(fact("ID_MODEL")) });
                add(format!("usb:{place}"), name, group, number(folder.join("authorized")) != Some(0), can_disable);
            }
            ("net", _) if folder.join("device").exists() => {
                let name = if fact("ID_MODEL_FROM_DATABASE").is_empty() { place.clone() } else { known() };
                let id = format!("net:{place}");
                // Only NetworkManager can turn it off.
                let enabled = is_enabled(&id);
                add(id, name, t!("Network"), enabled.unwrap_or(true), enabled.is_some());
            }
            ("pci", _) if fact("PCI_CLASS").starts_with("3") && fact("PCI_CLASS").len() == 5 => {
                add(format!("pci:{place}"), known(), t!("Graphics card"), true, false)
            }
            ("sound", _) if place.starts_with("card") => {
                let name = line(folder.join("device/product")).unwrap_or_else(known);
                add(format!("sound:{place}"), name, t!("Sound card"), true, false);
            }
            ("block", "disk") if !fact("ID_MODEL").is_empty() => {
                add(format!("disk:{place}"), plain(fact("ID_MODEL")), t!("Disk"), true, false)
            }
            ("input", _)
                if place.starts_with("input")
                    && !fact("NAME").is_empty()
                    && matches!(fact("ID_BUS"), "usb" | "bluetooth" | "i8042") =>
            {
                let is = |key: &str| fact(key) == "1";
                let group = if is("ID_INPUT_JOYSTICK") {
                    t!("Game controller")
                } else if is("ID_INPUT_KEYBOARD") {
                    t!("Keyboard")
                } else if is("ID_INPUT_MOUSE") || is("ID_INPUT_TOUCHPAD") {
                    t!("Mouse")
                } else {
                    continue;
                };
                add(format!("input:{place}"), fact("NAME").to_owned(), group, true, false);
            }
            _ => {}
        }
    }
    for (kind, name) in [("bluetooth", t!("Bluetooth")), ("wlan", t!("Wi-Fi"))] {
        let id = format!("radio:{kind}");
        if let Some(enabled) = is_enabled(&id) {
            add(id, name, t!("Wireless"), enabled, true);
        }
    }
    for monitor in display::monitors().unwrap_or_default() {
        add(format!("monitor:{}", monitor.device), monitor.name, t!("Monitor"), true, false);
    }
    // A keyboard with a volume wheel shows up several times.
    let mut seen = std::collections::HashSet::new();
    devices.retain(|device| device.can_disable || seen.insert((device.group.clone(), device.name.clone())));
    Ok(sorted(devices))
}

/// The switches for everything wireless of one kind.
fn radios(kind: &str) -> Vec<PathBuf> {
    let folders = fs::read_dir("/sys/class/rfkill").into_iter().flatten().flatten().map(|entry| entry.path());
    folders.filter(|folder| line(folder.join("type")).as_deref() == Some(kind)).collect()
}

/// `None` when the device isn't plugged in.
pub fn is_enabled(id: &str) -> Option<bool> {
    let (kind, name) = id.split_once(':').filter(|(_, name)| is_plain(name))?;
    match kind {
        "usb" => number(Path::new(USB).join(name).join("authorized")).map(|value| value != 0),
        "radio" => {
            let radios = radios(name);
            (!radios.is_empty()).then(|| radios.iter().any(|radio| number(radio.join("soft")) == Some(0)))
        }
        "net" => {
            const BY_SOMEBODY: &str = "39 ";
            const UNAVAILABLE: &str = "20 ";
            let text =
                output(quiet("nmcli").args(["-g", "GENERAL.STATE,GENERAL.REASON,GENERAL.TYPE", "device", "show", name]))
                    .ok()?;
            let mut lines = text.lines();
            let (state, reason, kind) = (lines.next()?, lines.next()?, lines.next()?);
            Some(!(reason.starts_with(BY_SOMEBODY) || kind == "wifi" && state.starts_with(UNAVAILABLE)))
        }
        _ => None,
    }
}

/// A name below `/sys`, and nothing that leads somewhere else.
fn is_plain(name: &str) -> bool {
    !name.is_empty() && !name.contains("..") && name.chars().all(|c| c.is_ascii_alphanumeric() || "-._:".contains(c))
}

pub fn needs_admin(id: &str) -> bool {
    id.starts_with("usb:")
}

pub fn set(id: &str, enabled: bool) -> Result<()> {
    let missing = || Error::new(t!("The device is not plugged in"));
    is_enabled(id).ok_or_else(missing)?;
    let (kind, name) = id.split_once(':').ok_or_else(missing)?;
    match kind {
        "usb" => Ok(fs::write(Path::new(USB).join(name).join("authorized"), if enabled { "1" } else { "0" })?),
        "radio" => radios(name).iter().try_for_each(|radio| switch_radio(radio, enabled)),
        "net" => output(quiet("nmcli").args(["device", if enabled { "connect" } else { "disconnect" }, name])).map(drop),
        _ => Err(Error::system(error::INVALID)),
    }
}

/// The user who sits at the computer may write to `/dev/rfkill`.
fn switch_radio(radio: &Path, on: bool) -> Result<()> {
    const CHANGE_ONE: u8 = 2;
    let index = number(radio.join("index")).unwrap_or(0) as u32;
    let mut event = index.to_ne_bytes().to_vec();
    // The kind of radio, what to do, blocked by us, blocked by a key on the computer.
    event.extend([0, CHANGE_ONE, u8::from(!on), 0]);
    Ok(fs::OpenOptions::new().write(true).open("/dev/rfkill")?.write_all(&event)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_udev() {
        let text = "P: /devices/pci0000:00/0000:00:14.0/usb1/1-4\nN: bus/usb/001/004\nE: SUBSYSTEM=usb\nE: DEVTYPE=usb_device\nE: ID_USB_INTERFACES=:0e0100:0e0200:010100:\n\n\
                    P: /devices/virtual/input/input9\nE: NAME=\"My Mouse\"\n";
        let found = parse(text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1]["NAME"], "My Mouse");
        assert_eq!(kind_of_usb(&found[0]["ID_USB_INTERFACES"]).map(|kind| kind.0).as_deref(), Some("Camera"));
        // A keyboard, and a headset with a volume knob.
        assert!(kind_of_usb(":030101:030000:").is_none() && kind_of_usb(":010100:030000:").is_none());
    }

    #[test]
    fn names_stay_in_their_folder() {
        assert!(is_plain("1-4.2") && is_plain("enp3s0") && !is_plain("../../etc") && !is_plain("a/b") && !is_plain(""));
        assert_eq!(is_enabled("usb:../../x"), None);
        assert!(needs_admin("usb:1-4") && !needs_admin("radio:wlan"));
    }
}
