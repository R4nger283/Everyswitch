//! The switches for the settings of the system: what people look for most in them, and what they would rather not have.

#[cfg_attr(windows, path = "tweaks/windows.rs")]
#[cfg_attr(target_os = "linux", path = "tweaks/linux.rs")]
mod system;

use serde::Serialize;

use crate::command_box::more;
use crate::operation::Action;
use crate::t;

pub use system::*;

/// One row on the settings page.
pub struct Tweak {
    pub id: &'static str,
    pub group: String,
    pub name: String,
    pub description: String,
    /// Empty for a switch, whose values are 0 and 1.
    pub options: Vec<String>,
    pub needs_explorer_restart: bool,
    pub needs_restart: bool,
    /// Ads, tracking and the like. They are on the page about bloat, and off is better.
    pub bloat: bool,
    /// Where its value is kept.
    kept: Kept,
}

/// A setting as the window shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: &'static str,
    pub group: String,
    pub name: String,
    pub description: String,
    pub options: Vec<String>,
    /// More words that find it.
    pub keywords: String,
    pub needs_explorer_restart: bool,
    pub needs_restart: bool,
    pub needs_admin: bool,
    pub bloat: bool,
    /// `None` when the system did not tell.
    pub value: Option<u32>,
}

impl Tweak {
    fn new(id: &'static str, group: &str, name: String, kept: Kept) -> Self {
        Self {
            id,
            group: group.to_owned(),
            name,
            description: String::new(),
            options: Vec::new(),
            needs_explorer_restart: false,
            needs_restart: kept.needs_admin(),
            bloat: false,
            kept,
        }
    }

    fn about(self, description: String) -> Self {
        Self { description, ..self }
    }

    fn options<const N: usize>(self, options: [String; N]) -> Self {
        Self { options: options.into(), ..self }
    }

    pub fn read(&self) -> Option<u32> {
        self.kept.read()
    }

    /// The change that brings the setting to `value`.
    pub fn action(&self, value: u32) -> Action {
        self.kept.action(value)
    }

    /// What the history calls the change.
    pub fn title(&self, value: u32) -> String {
        match self.options.get(value as usize) {
            Some(option) => format!("{}: {option}", self.name),
            None if value != 0 => t!("{0}: on", self.name),
            None => t!("{0}: off", self.name),
        }
    }

    pub fn row(&self) -> Row {
        Row {
            id: self.id,
            group: self.group.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            options: self.options.clone(),
            keywords: more(&self.name),
            needs_explorer_restart: self.needs_explorer_restart,
            needs_restart: self.needs_restart,
            needs_admin: self.kept.needs_admin(),
            bloat: self.bloat,
            value: self.read(),
        }
    }
}

pub fn find(id: &str) -> Option<Tweak> {
    all().into_iter().find(|tweak| tweak.id == id)
}

/// The settings that mean something on this computer.
pub fn rows() -> Vec<Row> {
    all().iter().map(Tweak::row).filter(is_offered).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_reads_and_builds() {
        let all = all();
        for (i, tweak) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|other| other.id != tweak.id), "{} twice", tweak.id);
            let highest = if tweak.options.is_empty() { 1 } else { tweak.options.len() as u32 - 1 };
            assert!(tweak.read().is_none_or(|value| value <= highest), "{}", tweak.id);
            assert!(tweak.kept.count().is_none_or(|count| count as u32 == highest + 1), "{}", tweak.id);
            for value in 0..=highest {
                let action = tweak.action(value);
                // What goes to the elevated helper has to get past it.
                assert!(!action.needs_admin() || action.is_allowed(), "{}", tweak.id);
                assert!(!tweak.title(value).is_empty());
            }
        }
    }
}
