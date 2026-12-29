//! The language of the interface. The key is the English text itself. Every other language has a file in
//! `languages/` with its texts by the English ones, which the window uses as well, and all of them have one in
//! `words/` for the command box.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

macro_rules! languages {
    ($($name:ident $code:literal $own_name:literal,)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Language {
            #[serde(rename = "en")]
            English,
            $(#[serde(rename = $code)] $name,)+
        }

        impl Language {
            pub const ALL: &[Self] = &[Self::English, $(Self::$name),+];

            pub fn code(self) -> &'static str {
                match self {
                    Self::English => "en",
                    $(Self::$name => $code,)+
                }
            }

            /// What the people who speak it call it.
            pub fn own_name(self) -> &'static str {
                match self {
                    Self::English => "English",
                    $(Self::$name => $own_name,)+
                }
            }

            fn file(self) -> &'static str {
                match self {
                    Self::English => "{}",
                    $(Self::$name => include_str!(concat!("../languages/", $code, ".json")),)+
                }
            }

            /// What the command box understands.
            pub(crate) fn words(self) -> &'static str {
                match self {
                    Self::English => include_str!("../words/en.json"),
                    $(Self::$name => include_str!(concat!("../words/", $code, ".json")),)+
                }
            }
        }
    };
}

languages! {
    Indonesian "id" "Bahasa Indonesia",
    Czech "cs" "Čeština",
    German "de" "Deutsch",
    Spanish "es" "Español",
    French "fr" "Français",
    Italian "it" "Italiano",
    Hungarian "hu" "Magyar",
    Dutch "nl" "Nederlands",
    Polish "pl" "Polski",
    Portuguese "pt-BR" "Português (Brasil)",
    Romanian "ro" "Română",
    Swedish "sv" "Svenska",
    Vietnamese "vi" "Tiếng Việt",
    Turkish "tr" "Türkçe",
    Greek "el" "Ελληνικά",
    Russian "ru" "Русский",
    Ukrainian "uk" "Українська",
    Arabic "ar" "العربية",
    Hindi "hi" "हिन्दी",
    Japanese "ja" "日本語",
    Korean "ko" "한국어",
    SimplifiedChinese "zh-CN" "简体中文",
    TraditionalChinese "zh-TW" "繁體中文",
}

impl Language {
    /// Its texts by the English ones. There are none for English.
    pub fn texts(self) -> &'static BTreeMap<String, String> {
        static TEXTS: [OnceLock<BTreeMap<String, String>>; Language::ALL.len()] =
            [const { OnceLock::new() }; Language::ALL.len()];
        TEXTS[self as usize].get_or_init(|| serde_json::from_str(self.file()).unwrap_or_default())
    }

    pub fn has_decimal_comma(self) -> bool {
        !matches!(self.code(), "en" | "ar" | "hi" | "ja" | "ko" | "zh-CN" | "zh-TW")
    }

    pub fn is_right_to_left(self) -> bool {
        self == Language::Arabic
    }

    /// The language of a tag like `de-AT`, `pt_BR.UTF-8` or `zh-Hant-HK`, if we speak it.
    pub fn of_tag(tag: &str) -> Option<Self> {
        let tag = tag.to_lowercase();
        let parts: Vec<&str> = tag.split(['-', '_', '.', '@']).collect();
        let is_traditional = parts.iter().any(|part| matches!(*part, "hant" | "tw" | "hk" | "mo"));
        let wanted = match parts[0] {
            "zh" => {
                if is_traditional {
                    "zh-TW"
                } else {
                    "zh-CN"
                }
            }
            spoken => spoken,
        };
        Self::ALL
            .iter()
            .copied()
            .find(|language| language.code() == wanted || language.code().split('-').next() == Some(wanted))
    }
}

static CURRENT: AtomicUsize = AtomicUsize::new(0);

pub fn current() -> Language {
    #[cfg(test)]
    if let Some(language) = crate::testing::LANGUAGE.get() {
        return language;
    }
    Language::ALL.get(CURRENT.load(Ordering::Relaxed)).copied().unwrap_or(Language::English)
}

pub fn set(language: Language) {
    CURRENT.store(language as usize, Ordering::Relaxed);
}

/// The first language of the system that we speak. Many people in Turkey use their computer in English, so there the
/// country counts too.
pub fn of_the_system() -> Language {
    let wanted = wanted();
    match wanted.iter().find_map(|tag| Language::of_tag(tag)).unwrap_or(Language::English) {
        Language::English if is_in_turkey() => Language::Turkish,
        language => language,
    }
}

/// The languages the user wants, the best one first.
#[cfg(windows)]
fn wanted() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows::core::PWSTR;
    let (mut count, mut size) = (0u32, 0u32);
    let mut buffer = Vec::new();
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size).is_ok() {
            buffer.resize(size as usize, 0u16);
            let _ = GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buffer.as_mut_ptr())), &mut size);
        }
    }
    buffer.split(|&c| c == 0).filter(|tag| !tag.is_empty()).map(String::from_utf16_lossy).collect()
}

#[cfg(windows)]
fn is_in_turkey() -> bool {
    let mut country = [0u16; 16];
    unsafe { windows::Win32::Globalization::GetUserDefaultGeoName(&mut country) };
    crate::win::text(&country) == "TR"
}

/// The languages the user wants, the best one first.
#[cfg(target_os = "linux")]
fn wanted() -> Vec<String> {
    let value = |name: &str| std::env::var(name).unwrap_or_default();
    // `LANGUAGE` is a list, but it only counts when there is a language at all.
    let main = ["LC_ALL", "LC_MESSAGES", "LANG"].map(value).into_iter().find(|tag| !tag.is_empty()).unwrap_or_default();
    let list = value("LANGUAGE");
    let more = list.split(':').filter(|tag| !tag.is_empty() && !matches!(main.as_str(), "" | "C" | "POSIX"));
    more.map(str::to_owned).chain([main.clone()]).collect()
}

/// The formats of dates and numbers are Turkish ones then.
#[cfg(target_os = "linux")]
fn is_in_turkey() -> bool {
    std::env::vars().any(|(name, value)| (name == "LANG" || name.starts_with("LC_")) && value.contains("_TR"))
}

pub fn lookup(key: &'static str) -> &'static str {
    current().texts().get(key).map_or(key, String::as_str)
}

/// The English texts behind a text of the current language. Two of them may have the same translation.
pub fn keys_of(text: &str) -> impl Iterator<Item = &str> {
    let translated =
        current().texts().iter().filter(move |(_, translation)| *translation == text).map(|(key, _)| key.as_str());
    let english = (current() == Language::English).then_some(text);
    english.into_iter().chain(translated)
}

pub fn fill(pattern: &str, values: &[&dyn Display]) -> String {
    let mut text = pattern.to_owned();
    for (i, value) in values.iter().enumerate() {
        text = text.replace(&format!("{{{i}}}"), &value.to_string());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_of_the_system() {
        assert_eq!(Language::of_tag("tr-TR"), Some(Language::Turkish));
        assert_eq!(Language::of_tag("tr_TR.UTF-8"), Some(Language::Turkish));
        assert_eq!(Language::of_tag("en-GB"), Some(Language::English));
        assert_eq!(Language::of_tag("pt_PT.UTF-8"), Some(Language::Portuguese));
        assert_eq!(Language::of_tag("zh-CN"), Some(Language::SimplifiedChinese));
        assert_eq!(Language::of_tag("zh_SG.UTF-8"), Some(Language::SimplifiedChinese));
        assert_eq!(Language::of_tag("zh-Hant-HK"), Some(Language::TraditionalChinese));
        assert_eq!(Language::of_tag("zh_TW"), Some(Language::TraditionalChinese));
        assert_eq!(Language::of_tag("C.UTF-8"), None);
        assert_eq!(Language::of_tag(""), None);
        assert!(Language::ALL.iter().enumerate().all(|(i, language)| *language as usize == i));
    }
}
