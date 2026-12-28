//! The parts of the computer, and those of them that can be turned off.

#[cfg_attr(windows, path = "devices/windows.rs")]
#[cfg_attr(target_os = "linux", path = "devices/linux.rs")]
mod system;

use serde::Serialize;

use crate::text;

pub use system::*;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub group: String,
    pub enabled: bool,
    pub problem: Option<String>,
    /// Parts without which the computer can't be used have no switch.
    pub can_disable: bool,
}

/// First those that can be turned off, then by group and name.
fn sorted(mut devices: Vec<Device>) -> Vec<Device> {
    devices.sort_by(|a, b| {
        let by_group = b.can_disable.cmp(&a.can_disable).then_with(|| text::compare(&a.group, &b.group));
        by_group.then_with(|| text::compare(&a.name, &b.name))
    });
    devices
}

pub fn may_disable(id: &str) -> bool {
    list().is_ok_and(|devices| devices.iter().any(|d| d.can_disable && d.id.eq_ignore_ascii_case(id)))
}
