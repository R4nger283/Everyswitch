//! Search normalization, sizes and durations.

use std::cmp::Ordering;

use crate::lang::{self, Language};
use crate::t;

/// "Çalışan Işık" becomes "calisan isik", so a search works without typing Turkish letters.
pub fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = true;
    for c in text.chars() {
        let c = match c {
            'İ' | 'I' | 'ı' | 'î' | 'Î' => 'i',
            'Ş' | 'ş' => 's',
            'Ğ' | 'ğ' => 'g',
            'Ü' | 'ü' | 'û' | 'Û' => 'u',
            'Ö' | 'ö' => 'o',
            'Ç' | 'ç' => 'c',
            'Â' | 'â' => 'a',
            '\'' | '’' | '"' | ',' | ';' | '(' | ')' => ' ',
            other => other.to_lowercase().next().unwrap_or(other),
        };
        if c == '\u{307}' {
            continue; // the dot that is left over from a lower-cased "İ"
        }
        if c.is_whitespace() {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Alphabetical order without caring about case or accents.
pub fn compare(a: &str, b: &str) -> Ordering {
    normalize(a).cmp(&normalize(b))
}

/// A number with the decimal comma of the language.
fn decimal(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    if lang::current() == Language::Turkish { text.replace('.', ",") } else { text }
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let digits = if value >= 100.0 || unit <= 1 { 0 } else { 1 };
    format!("{} {}", decimal(value, digits), UNITS[unit])
}

pub fn duration(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3_600, seconds / 60);
    if days >= 1 {
        t!("{0} d {1} h", days, hours % 24)
    } else if hours >= 1 && minutes % 60 == 0 {
        t!("{0} h", hours)
    } else if hours >= 1 {
        t!("{0} h {1} min", hours, minutes % 60)
    } else if minutes >= 1 {
        t!("{0} min", minutes)
    } else {
        t!("{0} s", seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::in_turkish;

    #[test]
    fn turkish_letters_are_simplified() {
        assert_eq!(normalize("Çalışan  IŞIK, Söğüş "), "calisan isik sogus");
        assert_eq!(normalize("IIS İSTANBUL"), "iis istanbul");
        assert_eq!(normalize("23:30'da kapat"), "23:30 da kapat");
        assert_eq!(normalize("  "), "");
    }

    #[test]
    fn sizes() {
        in_turkish(|| {
            assert_eq!(size(1_610_612_736), "1,5 GB");
            assert_eq!(size(476 << 30), "476 GB");
            assert_eq!(size(2048), "2 KB");
            assert_eq!(size(12), "12 B");
        });
        assert_eq!(size(1_610_612_736), "1.5 GB");
    }

    #[test]
    fn durations() {
        in_turkish(|| {
            assert_eq!(duration(125 * 60), "2 sa 5 dk");
            assert_eq!(duration(3600), "1 sa");
            assert_eq!(duration(26 * 3600), "1 gün 2 sa");
        });
        assert_eq!(duration(59), "59 s");
    }
}
