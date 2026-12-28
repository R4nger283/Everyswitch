//! Each desktop has its own way to change the resolution: Mutter (GNOME, Cinnamon) over D-Bus, Plasma through
//! `kscreen-doctor`, and everything else on X11 through `xrandr`.

mod mutter;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;

use super::{Control, Controls, Mode, Monitor, Setting};
use crate::linux::{Desktop, desktop, find_program, is_wayland, line, number, object, output, quiet, system_bus};
use crate::{Error, Result, t};

/// A monitor and its modes, each with the name the desktop has for it.
struct Output {
    device: String,
    name: Option<String>,
    main: bool,
    current: Mode,
    modes: Vec<(Mode, String)>,
}

fn outputs() -> Result<Vec<Output>> {
    if let Some(outputs) = mutter::outputs() {
        return outputs;
    }
    if has_kscreen() {
        return Ok(parse_kscreen(&serde_json::from_str(&output(quiet("kscreen-doctor").arg("-j"))?)?));
    }
    if !is_wayland() && find_program("xrandr").is_some() {
        return Ok(parse_xrandr(&output(quiet("xrandr").arg("--query"))?));
    }
    Err(Error::new(t!("Your desktop doesn't let programs see its monitors")))
}

fn has_kscreen() -> bool {
    desktop() == Desktop::Plasma && find_program("kscreen-doctor").is_some()
}

pub fn monitors() -> Result<Vec<Monitor>> {
    let monitor = |(i, output): (usize, Output)| {
        let mut modes: Vec<Mode> = output.modes.into_iter().map(|(mode, _)| mode).collect();
        modes.sort_by_key(|m| std::cmp::Reverse((u64::from(m.width) * u64::from(m.height), m.width, m.hz)));
        modes.dedup();
        let name = output
            .name
            .or_else(|| model(&output.device))
            .unwrap_or_else(|| if is_built_in(&output.device) { t!("Built-in screen") } else { t!("Monitor {0}", i + 1) });
        Monitor {
            device: output.device,
            name,
            main: output.main,
            current: output.current,
            modes,
            asks_itself: mutter::is_there(),
        }
    };
    Ok(outputs()?.into_iter().enumerate().map(monitor).collect())
}

fn find(device: &str) -> Result<Output> {
    let found = outputs()?.into_iter().find(|output| output.device == device);
    found.ok_or_else(|| Error::new(t!("This monitor is no longer connected")))
}

pub fn current_mode(device: &str) -> Result<Mode> {
    find(device).map(|output| output.current)
}

/// What the monitors showed before a mode was tried out.
static BEFORE: Mutex<BTreeMap<String, Mode>> = Mutex::new(BTreeMap::new());

/// The mode to come back to. Differs from the current one while a mode is being tried out.
pub fn saved_mode(device: &str) -> Result<Mode> {
    let before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner).get(device).copied();
    before.map_or_else(|| current_mode(device), Ok)
}

/// Without `keep` the mode is only tried out, and [`restore`] brings the one before it back.
pub fn set_mode(device: &str, mode: Mode, keep: bool) -> Result<()> {
    let now = find(device)?;
    let known = now.modes.iter().find(|(known, _)| *known == mode);
    let (_, name) = known.ok_or_else(|| Error::new(t!("The monitor does not support this mode")))?;
    if now.current != mode {
        show(device, name)?;
    }
    let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
    if keep {
        before.remove(device);
    } else {
        before.entry(device.to_owned()).or_insert(now.current);
    }
    Ok(())
}

fn show(device: &str, mode: &str) -> Result<()> {
    if mutter::is_there() {
        return mutter::show(device, mode);
    }
    if has_kscreen() {
        return output(quiet("kscreen-doctor").arg(format!("output.{device}.mode.{mode}"))).map(drop);
    }
    let (size, rate) = mode.split_once('@').ok_or_else(Error::unknown)?;
    output(quiet("xrandr").args(["--output", device, "--mode", size, "--rate", rate])).map(drop)
}

/// Goes back to the mode from before the trial.
pub fn restore(device: &str) {
    let before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner).get(device).copied();
    if let Some(mode) = before {
        let _ = set_mode(device, mode, true);
    }
}

/// `kscreen-doctor -j`
fn parse_kscreen(answer: &Value) -> Vec<Output> {
    let id = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
    let output = |output: &Value| {
        if output["enabled"] != true || output["connected"] == false {
            return None;
        }
        let mode = |mode: &Value| {
            let size = |key: &str| mode["size"][key].as_u64().map(|value| value as u32);
            let shown =
                Mode { width: size("width")?, height: size("height")?, hz: mode["refreshRate"].as_f64()?.round() as u32 };
            Some((shown, id(&mode["id"])))
        };
        let modes: Vec<(Mode, String)> = output["modes"].as_array()?.iter().filter_map(mode).collect();
        let now = id(&output["currentModeId"]);
        Some(Output {
            device: output["name"].as_str()?.to_owned(),
            name: None,
            // Plasma 5.27 counts the monitors, older ones only know a main one.
            main: output["priority"] == 1 || output["primary"] == true,
            current: modes.iter().find(|(_, id)| *id == now)?.0,
            modes,
        })
    };
    answer["outputs"].as_array().into_iter().flatten().filter_map(output).collect()
}

/// `xrandr --query`: a line for each plug, and indented ones for the modes with all their rates.
fn parse_xrandr(text: &str) -> Vec<Output> {
    let mut outputs: Vec<(Output, bool)> = Vec::new();
    for line in text.lines().skip(1) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if !line.starts_with(' ') {
            let device = words.first().copied().unwrap_or_default().to_owned();
            let main = words.get(2) == Some(&"primary");
            let current = Mode { width: 0, height: 0, hz: 0 };
            // What isn't plugged in still ends the list of the one before it.
            outputs
                .push((Output { device, name: None, main, current, modes: Vec::new() }, words.get(1) == Some(&"connected")));
            continue;
        }
        let Some((output, _)) = outputs.last_mut() else { continue };
        // Interlaced modes end with an `i`.
        let Some((width, height)) = words[0].split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        else {
            continue;
        };
        for rate in &words[1..] {
            let number = rate.trim_end_matches(['*', '+']);
            let Ok(hz) = number.parse::<f64>() else { continue };
            let mode = Mode { width, height, hz: hz.round() as u32 };
            if rate.contains('*') {
                output.current = mode;
            }
            output.modes.push((mode, format!("{width}x{height}@{number}")));
        }
    }
    outputs
        .into_iter()
        .filter(|(output, connected)| *connected && output.current.width > 0)
        .map(|(output, _)| output)
        .collect()
}

fn is_built_in(device: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|kind| device.starts_with(kind))
}

/// The folder of a monitor in the kernel, which writes `HDMI-A-1` where some desktops say `HDMI-1`.
fn folder(device: &str) -> Option<PathBuf> {
    let plain = |name: &str| name.replace("-A-", "-").to_lowercase();
    let folders = fs::read_dir("/sys/class/drm").ok()?.flatten().map(|entry| entry.path());
    folders.into_iter().find(|folder| {
        let name = folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        name.split_once('-').is_some_and(|(_, plug)| plain(plug) == plain(device))
            && line(folder.join("status")).as_deref() == Some("connected")
    })
}

/// The name written on the monitor.
fn model(device: &str) -> Option<String> {
    name_in_edid(&fs::read(folder(device)?.join("edid")).ok()?)
}

/// A monitor describes itself in 128 bytes. Four blocks of 18 bytes can hold texts; kind 0xFC is the name.
fn name_in_edid(edid: &[u8]) -> Option<String> {
    let blocks = edid.get(54..126)?.chunks(18);
    let name = blocks.into_iter().find(|block| block[..4] == [0, 0, 0, 0xFC])?;
    let name = String::from_utf8_lossy(&name[5..]).trim().to_owned();
    Some(name).filter(|name| !name.is_empty())
}

/// Turns the screen off. Moving the mouse or pressing a key brings it back.
pub fn turn_off() -> Result<()> {
    if is_wayland() && !has_kscreen() && !mutter::is_there() {
        return Err(Error::new(t!("Your system doesn't offer this")));
    }
    std::thread::spawn(|| {
        // A short wait, so that the click itself doesn't wake the screen again.
        std::thread::sleep(Duration::from_millis(700));
        if !is_wayland() {
            let _ = turn_off_x11();
        } else if has_kscreen() {
            let _ = output(quiet("kscreen-doctor").args(["--dpms", "off"]));
        } else {
            let _ = mutter::turn_off_for_a_while();
        }
    });
    Ok(())
}

fn turn_off_x11() -> std::result::Result<(), Box<dyn std::error::Error>> {
    use x11rb::protocol::dpms::{self, DPMSMode};
    let (connection, _) = x11rb::connect(None)?;
    dpms::enable(&connection)?.check()?;
    dpms::force_level(&connection, DPMSMode::OFF)?.check()?;
    Ok(())
}

// ---- brightness ----------------------------------------------------------------------------

/// The lamp behind a built-in screen.
fn lamp() -> Option<PathBuf> {
    let lamps = fs::read_dir("/sys/class/backlight").ok()?.flatten().map(|entry| entry.path());
    // The order that the kernel recommends.
    let rank = |lamp: &PathBuf| match line(lamp.join("type")).as_deref() {
        Some("firmware") => 0,
        Some("platform") => 1,
        _ => 2,
    };
    lamps.into_iter().min_by_key(rank)
}

fn brightness_of(lamp: &Path) -> Option<u32> {
    let highest = number(lamp.join("max_brightness")).filter(|highest| *highest > 0)?;
    Some((number(lamp.join("brightness"))? as f64 * 100.0 / highest as f64).round() as u32)
}

/// logind writes it for whoever sits at the computer.
fn set_lamp(lamp: &Path, percent: u32) -> Result<()> {
    let highest = number(lamp.join("max_brightness")).unwrap_or(0) as f64;
    // On many laptops nothing at all can be seen at 0.
    let value = (highest * f64::from(percent.max(1)) / 100.0).round().max(1.0) as u32;
    let name = lamp.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let session = object(
        system_bus()?,
        "org.freedesktop.login1",
        "/org/freedesktop/login1/session/auto",
        "org.freedesktop.login1.Session",
    )?;
    session.call_method("SetBrightness", &("backlight", name.as_str(), value))?;
    Ok(())
}

/// The number of the wires that lead to a monitor. `ddcutil` talks to it over those, if it is installed.
fn wires(device: &str) -> Option<String> {
    let folder = folder(device)?;
    let name = |path: PathBuf| path.file_name().and_then(|name| name.to_str()?.strip_prefix("i2c-").map(str::to_owned));
    let own = folder.join("ddc").canonicalize().ok().and_then(name);
    own.or_else(|| fs::read_dir(&folder).ok()?.flatten().find_map(|entry| name(entry.path())))
}

const CODES: [(Control, &str); 2] = [(Control::Brightness, "10"), (Control::Contrast, "12")];

/// `VCP 10 C 50 100`: the number of the setting, its kind, the value and the highest one.
fn parse_setting(text: &str, code: &str) -> Option<(u32, u32)> {
    let mut words = text
        .lines()
        .find_map(|line| line.strip_prefix("VCP ")?.strip_prefix(code)?.strip_prefix(" C "))
        .map(str::split_whitespace)?;
    let (now, highest) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
    (highest > 0).then_some((now, highest))
}

pub fn read_controls() -> Vec<Controls> {
    let has_ddcutil = find_program("ddcutil").is_some();
    let read = |output: Output| {
        if is_built_in(&output.device) {
            return Controls {
                brightness: lamp().and_then(|lamp| brightness_of(&lamp)),
                device: output.device,
                contrast: None,
            };
        }
        let wires = wires(&output.device).filter(|_| has_ddcutil);
        let answer = wires
            .and_then(|wires| self::output(quiet("ddcutil").args(["--bus", &wires, "--brief", "getvcp", "10", "12"])).ok())
            .unwrap_or_default();
        let percent = |code: &str| {
            parse_setting(&answer, code).map(|(now, highest)| (f64::from(now) * 100.0 / f64::from(highest)).round() as u32)
        };
        Controls { device: output.device, brightness: percent("10"), contrast: percent("12") }
    };
    outputs().unwrap_or_default().into_iter().map(read).collect()
}

pub fn write_controls(pending: &BTreeMap<Setting, u32>) {
    let has_ddcutil = find_program("ddcutil").is_some();
    for output in outputs().unwrap_or_default() {
        for ((device, control), percent) in pending {
            if device.as_ref().is_some_and(|device| *device != output.device) {
                continue;
            }
            if is_built_in(&output.device) {
                if let (Control::Brightness, Some(lamp)) = (control, lamp()) {
                    let _ = set_lamp(&lamp, *percent);
                }
            } else if let Some(wires) = wires(&output.device).filter(|_| has_ddcutil)
                && let Some((_, code)) = CODES.iter().find(|(known, _)| known == control)
            {
                // Nearly every monitor counts to 100 here.
                let _ = self::output(quiet("ddcutil").args([
                    "--bus",
                    &wires,
                    "--noverify",
                    "setvcp",
                    code,
                    &percent.to_string(),
                ]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_xrandr() {
        let text = "Screen 0: minimum 320 x 200, current 3840 x 1080, maximum 16384 x 16384\n\
                    HDMI-1 connected primary 1920x1080+0+0 (normal left inverted right x axis y axis) 527mm x 296mm\n   \
                       1920x1080     60.00*+  50.00    59.94  \n   \
                       1920x1080i    60.00    50.00  \n   \
                       1280x720      60.00  \n\
                    DP-1 disconnected (normal left inverted right x axis y axis)\n\
                    DP-2 connected 1920x1080+1920+0 (normal) 527mm x 296mm\n   \
                       1920x1080    143.85*   60.00 +\n";
        let outputs = parse_xrandr(text);
        assert_eq!(
            outputs.iter().map(|output| (output.device.as_str(), output.main)).collect::<Vec<_>>(),
            [("HDMI-1", true), ("DP-2", false)]
        );
        assert_eq!(outputs[0].current, Mode { width: 1920, height: 1080, hz: 60 });
        assert_eq!(outputs[0].modes.len(), 4);
        assert_eq!(outputs[1].modes[0], (Mode { width: 1920, height: 1080, hz: 144 }, "1920x1080@143.85".to_owned()));
        assert_eq!(outputs[1].modes.len(), 2);
    }

    #[test]
    fn answers_of_plasma() {
        let answer = serde_json::json!({ "outputs": [
            { "id": 1, "name": "HDMI-A-1", "enabled": true, "connected": true, "priority": 1, "currentModeId": "2",
              "modes": [{ "id": "1", "refreshRate": 59.95, "size": { "width": 1280, "height": 720 } }, { "id": "2", "refreshRate": 239.76, "size": { "width": 1920, "height": 1080 } }] },
            { "id": 2, "name": "DP-1", "enabled": false, "connected": true, "currentModeId": "", "modes": [] },
        ] });
        let outputs = parse_kscreen(&answer);
        assert_eq!(outputs.len(), 1);
        assert_eq!((outputs[0].current.hz, outputs[0].main, outputs[0].modes[1].1.as_str()), (240, true, "2"));
    }

    #[test]
    fn what_a_monitor_says_about_itself() {
        let mut edid = vec![0u8; 128];
        edid[72..90].copy_from_slice(b"\0\0\0\xFC\0LG ULTRAGEAR\n");
        assert_eq!(name_in_edid(&edid).as_deref(), Some("LG ULTRAGEAR"));
        assert_eq!(name_in_edid(&[0; 128]), None);
        assert_eq!(name_in_edid(&[]), None);
        let answer = "VCP 10 C 45 90\nVCP 12 ERR\n";
        assert_eq!((parse_setting(answer, "10"), parse_setting(answer, "12")), (Some((45, 90)), None));
    }
}
