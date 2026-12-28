//! The language of the interface. The key is the English text itself; the Turkish texts are in
//! `languages/tr.json`, which the window uses as well.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::{GetUserDefaultGeoName, GetUserDefaultUILanguage};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "tr")]
    Turkish,
}

pub const TURKISH_JSON: &str = include_str!("../languages/tr.json");

static TURKISH: LazyLock<BTreeMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(TURKISH_JSON).unwrap_or_default());
static USE_TURKISH: AtomicBool = AtomicBool::new(false);

pub fn current() -> Language {
    #[cfg(test)]
    if let Some(language) = crate::testing::LANGUAGE.get() {
        return language;
    }
    if USE_TURKISH.load(Ordering::Relaxed) { Language::Turkish } else { Language::English }
}

pub fn set(language: Language) {
    USE_TURKISH.store(language == Language::Turkish, Ordering::Relaxed);
}

/// Many people in Turkey use Windows in English, so the country counts as well as the display language.
pub fn of_the_system() -> Language {
    const TURKISH_LANGUAGE: u16 = 0x1F;
    let mut country = [0u16; 16];
    let (display, _) = unsafe { (GetUserDefaultUILanguage(), GetUserDefaultGeoName(&mut country)) };
    if display & 0x3FF == TURKISH_LANGUAGE || crate::win::text(&country) == "TR" {
        Language::Turkish
    } else {
        Language::English
    }
}

pub fn lookup(key: &'static str) -> &'static str {
    match current() {
        Language::English => key,
        Language::Turkish => TURKISH.get(key).map_or(key, String::as_str),
    }
}

pub fn fill(pattern: &str, values: &[&dyn Display]) -> String {
    let mut text = pattern.to_owned();
    for (i, value) in values.iter().enumerate() {
        text = text.replace(&format!("{{{i}}}"), &value.to_string());
    }
    text
}
