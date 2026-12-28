//! The window manager of GNOME. Cinnamon's Muffin is a copy of it under another name.

use std::collections::HashMap;
use std::time::Duration;

use zbus::blocking::Proxy;
use zbus::zvariant::{OwnedValue, Value};

use super::Output;
use crate::display::Mode;
use crate::linux::{Desktop, desktop, object, session_bus};
use crate::{Error, Result, t};

type Facts = HashMap<String, OwnedValue>;
/// The plug, who made the monitor, its model and its serial number.
type Name = (String, String, String, String);
/// Its id, width, height, rate, the scale that suits it, all scales it can have.
type ModeOf = (String, i32, i32, f64, f64, Vec<f64>, Facts);
type MonitorOf = (Name, Vec<ModeOf>, Facts);
/// A part of the desktop: x, y, scale, how it is turned, whether it is the main one, and the monitors that show it.
type Part = (i32, i32, f64, u32, bool, Vec<Name>, Facts);
type State = (u32, Vec<MonitorOf>, Vec<Part>, Facts);
/// The same the other way round: each monitor with the id of its mode.
type NewPart<'a> = (i32, i32, f64, u32, bool, Vec<(String, String, HashMap<&'a str, Value<'a>>)>);

pub fn is_there() -> bool {
    matches!(desktop(), Desktop::Gnome | Desktop::Cinnamon) && config().is_ok_and(|config| read(&config).is_ok())
}

fn config() -> Result<Proxy<'static>> {
    let (service, path) = match desktop() {
        Desktop::Cinnamon => ("org.cinnamon.Muffin.DisplayConfig", "/org/cinnamon/Muffin/DisplayConfig"),
        _ => ("org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig"),
    };
    object(session_bus()?, service, path, service)
}

/// Knows how long nobody has touched the mouse or a key.
fn idle_monitor() -> Result<Proxy<'static>> {
    let (service, path) = match desktop() {
        Desktop::Cinnamon => ("org.cinnamon.Muffin.IdleMonitor", "/org/cinnamon/Muffin/IdleMonitor/Core"),
        _ => ("org.gnome.Mutter.IdleMonitor", "/org/gnome/Mutter/IdleMonitor/Core"),
    };
    object(session_bus()?, service, path, service)
}

fn read(config: &Proxy) -> Result<State> {
    Ok(config.call("GetCurrentState", &())?)
}

fn is(facts: &Facts, key: &str) -> bool {
    facts.get(key).is_some_and(|value| matches!(**value, Value::Bool(true)))
}

fn text(facts: &Facts, key: &str) -> Option<String> {
    facts.get(key).and_then(|value| if let Value::Str(text) = &**value { Some(text.to_string()) } else { None })
}

/// `None` where another window manager is running.
pub fn outputs() -> Option<Result<Vec<Output>>> {
    if !matches!(desktop(), Desktop::Gnome | Desktop::Cinnamon) {
        return None;
    }
    let (_, monitors, parts, _) = read(&config().ok()?).ok()?;
    Some(Ok(monitors.into_iter().filter_map(|monitor| describe(monitor, &parts)).collect()))
}

fn describe((name, modes, facts): MonitorOf, parts: &[Part]) -> Option<Output> {
    // One without a part of the desktop is turned off.
    let part = parts.iter().find(|part| part.5.contains(&name))?;
    let mode_of = |mode: &ModeOf| Mode { width: mode.1 as u32, height: mode.2 as u32, hz: mode.3.round() as u32 };
    let current = modes.iter().find(|mode| is(&mode.6, "is-current"))?;
    // Among modes that look the same to people, the one like the current one comes first.
    let kind = |mode: &ModeOf| text(&mode.6, "refresh-rate-mode");
    let mut usable: Vec<&ModeOf> = modes.iter().filter(|mode| !is(&mode.6, "is-interlaced")).collect();
    usable.sort_by_key(|mode| (mode.0 != current.0, kind(mode) != kind(current)));
    // Without a name of its own a monitor has a number like 0x0001.
    let model = Some(name.2).filter(|model| !model.is_empty() && !model.starts_with("0x"));
    Some(Output {
        device: name.0,
        name: if is(&facts, "is-builtin") {
            Some(t!("Built-in screen"))
        } else {
            model.or_else(|| text(&facts, "display-name"))
        },
        main: part.4,
        current: mode_of(current),
        modes: usable.iter().map(|mode| (mode_of(mode), mode.0.clone())).collect(),
    })
}

/// Switches to another mode. GNOME then asks whether it looks right.
pub fn show(device: &str, mode: &str) -> Result<()> {
    const KEEP: u32 = 2;
    let config = config()?;
    let (serial, monitors, parts, facts) = read(&config)?;
    let parts = rearrange(&monitors, &parts, is_logical(&facts), device, mode)
        .ok_or_else(|| Error::new(t!("The monitor does not support this mode")))?;
    config.call_method("ApplyMonitorsConfig", &(serial, KEEP, parts, HashMap::<&str, Value>::new()))?;
    Ok(())
}

/// Whether the places on the desktop are counted in points (after scaling) or in pixels.
fn is_logical(facts: &Facts) -> bool {
    facts.get("layout-mode").is_some_and(|mode| matches!(**mode, Value::U32(1)))
}

/// The desktop with one monitor in another mode. What lies right of it or below moves along, so that no gap opens.
fn rearrange<'a>(
    monitors: &[MonitorOf],
    parts: &[Part],
    logical: bool,
    device: &str,
    new_mode: &str,
) -> Option<Vec<NewPart<'a>>> {
    let modes_of = |name: &Name| monitors.iter().find(|monitor| monitor.0 == *name).map(|monitor| &monitor.1);
    let current = |name: &Name| modes_of(name)?.iter().find(|mode| is(&mode.6, "is-current"));
    let size = |mode: &ModeOf, scale: f64, turned: u32| {
        let (width, height) = if turned % 2 == 1 { (mode.2, mode.1) } else { (mode.1, mode.2) };
        let part = |length: i32| if logical { (f64::from(length) / scale).round() as i32 } else { length };
        (part(width), part(height))
    };
    let changed = parts.iter().find(|part| part.5.iter().any(|name| name.0 == device))?;
    let name = changed.5.iter().find(|name| name.0 == device)?;
    let new = modes_of(name)?.iter().find(|mode| mode.0 == new_mode)?;
    // Not every mode can be shown at every scale.
    let scale =
        new.5.iter().copied().min_by(|a, b| (a - changed.2).abs().total_cmp(&(b - changed.2).abs())).unwrap_or(changed.2);
    let (old_size, new_size) = (size(current(name)?, changed.2, changed.3), size(new, scale, changed.3));
    let part = |part: &Part| {
        let is_changed = part.5.iter().any(|name| name.0 == device);
        let shown = |name: &Name| {
            Some((name.0.clone(), if name.0 == device { new.0.clone() } else { current(name)?.0.clone() }, HashMap::new()))
        };
        let shown = part.5.iter().map(shown).collect::<Option<Vec<_>>>()?;
        let x = if part.0 >= changed.0 + old_size.0 { part.0 + new_size.0 - old_size.0 } else { part.0 };
        let y = if part.1 >= changed.1 + old_size.1 { part.1 + new_size.1 - old_size.1 } else { part.1 };
        Some((x, y, if is_changed { scale } else { part.2 }, part.3, part.4, shown))
    };
    parts.iter().map(part).collect()
}

/// Turns the screen off until somebody touches the mouse or a key. The desktop only wakes screens that it has turned
/// off itself, so that is our work here.
pub fn turn_off_for_a_while() -> Result<()> {
    const ON: i32 = 0;
    const OFF: i32 = 3;
    let (config, idle) = (config()?, idle_monitor()?);
    let idle_time = || idle.call::<_, _, u64>("GetIdletime", &());
    // Without this answer the screen would stay black.
    let mut before = idle_time()?;
    config.set_property("PowerSaveMode", OFF)?;
    while let Ok(now) = idle_time()
        && now >= before
        && config.get_property("PowerSaveMode").is_ok_and(|mode: i32| mode == OFF)
    {
        before = now;
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok(config.set_property("PowerSaveMode", ON)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(plug: &str) -> Name {
        (plug.to_owned(), "ACM".to_owned(), "Screen".to_owned(), "1".to_owned())
    }

    fn mode(id: &str, width: i32, height: i32, current: bool) -> ModeOf {
        let facts = Facts::from([("is-current".to_owned(), OwnedValue::from(current))]);
        (id.to_owned(), width, height, 59.95, 1.0, vec![1.0, 2.0], facts)
    }

    fn two_monitors() -> (Vec<MonitorOf>, Vec<Part>) {
        let big = (name("DP-1"), vec![mode("a", 3840, 2160, true), mode("b", 1920, 1080, false)], Facts::new());
        let small = (name("DP-2"), vec![mode("c", 1920, 1080, true)], Facts::new());
        let parts = vec![
            (0, 0, 2.0, 0, true, vec![name("DP-1")], Facts::new()),
            (1920, 0, 1.0, 0, false, vec![name("DP-2")], Facts::new()),
        ];
        (vec![big, small], parts)
    }

    #[test]
    fn neighbors_move_along() {
        let (monitors, parts) = two_monitors();
        let new = rearrange(&monitors, &parts, true, "DP-1", "b").unwrap();
        // 1920 pixels at the scale 2 are 960 points.
        assert_eq!((new[0].0, new[0].2, new[0].5[0].1.as_str()), (0, 2.0, "b"));
        assert_eq!((new[1].0, new[1].1, new[1].5[0].1.as_str()), (960, 0, "c"));
        assert!(rearrange(&monitors, &parts, true, "DP-1", "nothing").is_none());
        assert!(rearrange(&monitors, &parts, true, "DP-9", "b").is_none());
    }

    #[test]
    fn what_people_see() {
        let (monitors, parts) = two_monitors();
        let outputs: Vec<Output> = monitors.into_iter().filter_map(|monitor| describe(monitor, &parts)).collect();
        assert_eq!(
            (outputs[0].device.as_str(), outputs[0].name.as_deref(), outputs[0].main),
            ("DP-1", Some("Screen"), true)
        );
        assert_eq!(outputs[0].current, Mode { width: 3840, height: 2160, hz: 60 });
        assert_eq!(outputs[0].modes.len(), 2);
    }
}
