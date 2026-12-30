//! The desktop shows it, the way it shows those of all programs.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use zbus::zvariant::Value;

use crate::{Result, linux};

const MILLISECONDS: i32 = 2000;

pub fn show(text: &str, bad: bool) {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let tell = || -> Result<u32> {
        let name = "org.freedesktop.Notifications";
        let desktop = linux::object(linux::session_bus()?, name, "/org/freedesktop/Notifications", name)?;
        // It doesn't stay in the list of what was missed.
        let hints = HashMap::from([("transient", Value::from(true)), ("urgency", Value::from(1u8))]);
        let icon = if bad { "dialog-warning" } else { "io.github.r4nger283.everyswitch" };
        let nothing: &[&str] = &[];
        let last = LAST.load(Ordering::Relaxed);
        Ok(desktop.call("Notify", &("Everyswitch", last, icon, text, "", nothing, hints, MILLISECONDS))?)
    };
    if let Ok(id) = tell() {
        LAST.store(id, Ordering::Relaxed);
    }
}
