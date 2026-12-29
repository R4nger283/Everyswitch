//! Search normalization, sizes and durations.

use std::cmp::Ordering;

use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};

use crate::{lang, t};

/// "Çalışan Işık" becomes "calisan isik": without capitals, accents and other differences that nobody types while
/// searching. This works for every script. Quotes, commas and brackets become spaces.
pub fn normalize(text: &str) -> String {
    const COMPOSED: ComposingNormalizerBorrowed<'_> = ComposingNormalizerBorrowed::new_nfkc();
    const DECOMPOSED: DecomposingNormalizerBorrowed<'_> = DecomposingNormalizerBorrowed::new_nfkd();
    let mut out = String::with_capacity(text.len());
    let composed = COMPOSED.normalize(text);
    let mut chars = composed.chars().map(latin_digit).peekable();
    while let Some(c) = chars.next() {
        let is_in_number = out.ends_with(|c: char| c.is_ascii_digit()) && chars.peek().is_some_and(char::is_ascii_digit);
        match c {
            ',' | '\u{66b}' if is_in_number => out.push('.'),
            // The marks of Japanese letters make other letters of them, those of all others can go.
            '\u{3040}'..='\u{30fa}' | '\u{30fc}'..='\u{30ff}' => out.push(c),
            c if c.is_whitespace() || is_separator(c) => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            c => DECOMPOSED.normalize_iter(c.to_lowercase()).filter(|c| !is_mark(*c)).for_each(|c| simplify(c, &mut out)),
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Arabic, Persian and Indian digits.
fn latin_digit(c: char) -> char {
    let zero = match c {
        '\u{660}'..='\u{669}' => 0x660,
        '\u{6f0}'..='\u{6f9}' => 0x6f0,
        '\u{966}'..='\u{96f}' => 0x966,
        _ => return c,
    };
    char::from_digit(c as u32 - zero, 10).unwrap_or(c)
}

fn is_separator(c: char) -> bool {
    matches!(
        c,
        '\'' | '"' | ',' | ';' | '(' | ')' | '!' | '?' | '´' | '`' | '\u{2018}'
            ..='\u{201f}' | '«' | '»' | '،' | '؛' | '؟' | '。' | '、' | '・' | '「' | '」' | '।'
    )
}

/// Accents, the vowels above and below Arabic letters, and signs that nobody sees.
fn is_mark(c: char) -> bool {
    matches!(
        c,
        '\u{300}'..='\u{36f}' | '\u{640}' | '\u{64b}'..='\u{655}' | '\u{670}' | '\u{93c}' | '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
    )
}

/// Letters that are more than one with an accent.
fn simplify(c: char, out: &mut String) {
    let simple = match c {
        'ı' => "i",
        'ł' => "l",
        'đ' | 'ð' => "d",
        'ø' => "o",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        'ς' => "σ",
        'ى' => "ي",
        'ة' => "ه",
        _ => return out.push(c),
    };
    out.push_str(simple);
}

/// Alphabetical order without caring about case or accents.
pub fn compare(a: &str, b: &str) -> Ordering {
    normalize(a).cmp(&normalize(b))
}

/// A number with the decimal comma of the language.
fn decimal(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    if lang::current().has_decimal_comma() { text.replace('.', ",") } else { text }
}

/// Keeps something like "1.5 GB" together. In a line that is written from right to left its two parts would else change
/// places.
fn figure(text: String) -> String {
    if lang::current().is_right_to_left() { format!("\u{2066}{text}\u{2069}") } else { text }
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
    figure(format!("{} {}", decimal(value, digits), UNITS[unit]))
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
    use crate::lang::Language::{Arabic, Turkish};
    use crate::testing::in_language;

    #[test]
    fn letters_are_simplified() {
        assert_eq!(normalize("Çalışan  IŞIK, Söğüş "), "calisan isik sogus");
        assert_eq!(normalize("IIS İSTANBUL"), "iis istanbul");
        assert_eq!(normalize("23:30'da kapat"), "23:30 da kapat");
        assert_eq!(normalize("1,5 saat, ve"), "1.5 saat ve");
        assert_eq!(normalize("  "), "");
        assert_eq!(normalize("Größe Łódź Đà Nẵng œuvre"), "grosse lodz da nang oeuvre");
        assert_eq!(normalize("Ёлка Йод Ήχος"), "елка иод ηχοσ");
        assert_eq!(normalize("إيقاف ٤٥ دقيقة"), "ايقاف 45 دقيقه");
        assert_eq!(normalize("ボリューム　３０、終了"), "ボリューム 30 終了");
    }

    #[test]
    fn sizes() {
        in_language(Turkish, || {
            assert_eq!(size(1_610_612_736), "1,5 GB");
            assert_eq!(size(476 << 30), "476 GB");
            assert_eq!(size(2048), "2 KB");
            assert_eq!(size(12), "12 B");
        });
        in_language(Arabic, || assert_eq!(size(1_610_612_736), "\u{2066}1.5 GB\u{2069}"));
        assert_eq!(size(1_610_612_736), "1.5 GB");
    }

    #[test]
    fn durations() {
        in_language(Turkish, || {
            assert_eq!(duration(125 * 60), "2 sa 5 dk");
            assert_eq!(duration(3600), "1 sa");
            assert_eq!(duration(26 * 3600), "1 gün 2 sa");
        });
        assert_eq!(duration(59), "59 s");
    }
}
