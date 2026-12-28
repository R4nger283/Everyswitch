//! What the words of a request mean. Every language has a list in `words/`.
//!
//! The box understands the language of the window, that of the system and English, whichever somebody types.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::lang::{self, Language};
use crate::text::normalize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Meaning {
    Volume,
    Mute,
    Unmute,
    Microphone,
    Brightness,
    Screen,
    /// Play or pause, which is the same button.
    Play,
    Next,
    Previous,
    Song,
    Computer,
    ShutDown,
    Restart,
    Sleep,
    Hibernate,
    Lock,
    SignOut,
    Cancel,
    On,
    Off,
    Second,
    Minute,
    Hour,
    /// Stands behind the hour of a clock, like "Uhr".
    Clock,
    Half,
    HalfHour,
    /// The half in "one and a half hours".
    AndHalf,
    One,
    /// Stands before a time of the day.
    At,
    /// Stands before a duration.
    In,
    Am,
    Pm,
    /// Says nothing here.
    Noise,
}

#[derive(Deserialize)]
struct File {
    /// How many letters the language may put behind a word: "discordu", "servisleri".
    endings: usize,
    words: BTreeMap<Meaning, String>,
    /// More words that find something, by its English name.
    #[serde(default)]
    more: BTreeMap<String, String>,
}

struct Phrase {
    language: Language,
    words: Vec<String>,
    meaning: Meaning,
    endings: usize,
}

struct List {
    phrases: Vec<Phrase>,
    more: BTreeMap<String, String>,
}

fn list(language: Language) -> &'static List {
    static LISTS: [OnceLock<List>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    LISTS[language as usize].get_or_init(|| {
        let Ok(File { endings, words, more }) = serde_json::from_str(language.words()) else {
            return List { phrases: Vec::new(), more: BTreeMap::new() };
        };
        let phrases = words.into_iter().flat_map(|(meaning, phrases)| {
            phrases
                .split(", ")
                .map(|phrase| Phrase { language, words: split(phrase), meaning, endings })
                .filter(|phrase| !phrase.words.is_empty())
                .collect::<Vec<_>>()
        });
        List { phrases: phrases.collect(), more }
    })
}

fn lists() -> impl Iterator<Item = &'static List> {
    let spoken = [lang::current(), lang::of_the_system(), Language::English];
    (0..spoken.len()).filter(move |&i| !spoken[..i].contains(&spoken[i])).map(move |i| list(spoken[i]))
}

/// More words that find the thing with this name, and its English name.
pub fn more(name: &str) -> String {
    let mut found = Vec::new();
    for key in lang::keys_of(name) {
        found.push(key);
        found.extend(lists().filter_map(|list| list.more.get(key)).map(String::as_str));
    }
    found.join(" ")
}

/// One word, or several that mean one thing together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Token {
    pub words: Vec<String>,
    pub meanings: Vec<Meaning>,
}

impl Token {
    pub fn is(&self, meaning: Meaning) -> bool {
        self.meanings.contains(&meaning)
    }

    pub fn is_any(&self, meanings: &[Meaning]) -> bool {
        meanings.iter().any(|meaning| self.is(*meaning))
    }

    pub fn number(&self) -> Option<f64> {
        self.words.first().filter(|_| self.words.len() == 1)?.parse().ok().filter(|n: &f64| n.is_finite() && *n >= 0.0)
    }

    /// The hour and the minute of "23:30", or of "23.30" where it can't be anything else.
    pub fn clock(&self, with_point: bool) -> Option<(u32, u32)> {
        let word = self.words.first()?;
        let (hour, minute) =
            word.split_once(':').or_else(|| word.split_once('.').filter(|(_, minute)| with_point && minute.len() == 2))?;
        Some((hour.parse().ok()?, minute.parse().ok()?))
    }
}

/// What was typed, in words whose meaning is known where they have one.
pub fn read(input: &str) -> Vec<Token> {
    let phrases: Vec<&Phrase> = lists().flat_map(|list| &list.phrases).collect();
    let mut pieces = Vec::new();
    for word in split(input) {
        cut(&word, &phrases, &mut pieces);
    }
    let mut tokens = Vec::new();
    let mut rest = pieces.as_slice();
    while !rest.is_empty() {
        let best = phrases.iter().filter_map(|phrase| phrase.fit(rest)).max();
        let count = best.map_or(1, |(count, ..)| count);
        let fitting: Vec<_> = phrases.iter().filter(|phrase| best.is_some() && phrase.fit(rest) == best).collect();
        // The German "an" switches something on, whatever it is in English.
        let in_first: Vec<_> = fitting.iter().filter(|phrase| phrase.language == fitting[0].language).collect();
        let says_something = in_first.iter().all(|phrase| !matches!(phrase.meaning, Meaning::Noise | Meaning::In));
        let counting = fitting.iter().filter(|phrase| !says_something || phrase.language == fitting[0].language);
        let mut meanings: Vec<Meaning> = counting.map(|phrase| phrase.meaning).collect();
        meanings.sort_unstable();
        meanings.dedup();
        tokens.push(Token { words: rest[..count].to_vec(), meanings });
        rest = &rest[count..];
    }
    tokens
}

/// The words of a name or a request in their simplest form.
pub fn split(text: &str) -> Vec<String> {
    normalize(&text.replace(['%', '٪', '-', '_', '/'], " "))
        .split(' ')
        .map(|word| word.trim_end_matches('.'))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn letters(word: &str) -> usize {
    word.chars().count()
}

impl Phrase {
    /// How many pieces it covers at the start of these, and how well: whole words are better than words with an ending.
    fn fit(&self, pieces: &[String]) -> Option<(usize, bool, usize)> {
        let count = self.words.len();
        let (last, before) = self.words.split_last()?;
        if pieces.len() < count || !before.iter().zip(pieces).all(|(word, piece)| word == piece) {
            return None;
        }
        let piece = &pieces[count - 1];
        let has_ending =
            || letters(last) >= 3 && piece.starts_with(last.as_str()) && letters(piece) - letters(last) <= self.endings;
        (piece == last || has_ending()).then(|| (count, piece == last, letters(last)))
    }

    fn is_unit(&self) -> bool {
        matches!(self.meaning, Meaning::Second | Meaning::Minute | Meaning::Hour | Meaning::Clock)
    }
}

// ---- cutting words apart ---------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Digits,
    Letters,
    /// Chinese and Japanese, which are written without spaces.
    Unspaced,
}

fn kind(c: char) -> Kind {
    match c {
        '0'..='9' => Kind::Digits,
        '\u{3005}'..='\u{3007}'
        | '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{3ffff}' => Kind::Unspaced,
        _ => Kind::Letters,
    }
}

/// "45dk" becomes "45" and "dk", and "音量を30に" becomes "音量", "を", "30" and "に". "7zip" stays one word.
fn cut(word: &str, phrases: &[&Phrase], pieces: &mut Vec<String>) {
    let mut runs: Vec<(Kind, String)> = Vec::new();
    let chars: Vec<char> = word.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let is_digit = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(char::is_ascii_digit);
        // The point of "1.5" and the colon of "23:30" belong to the number.
        let kind = if matches!(c, '.' | ':') && is_digit(i.checked_sub(1)) && is_digit(Some(i + 1)) {
            Kind::Digits
        } else {
            kind(c)
        };
        match runs.last_mut() {
            Some((last, run)) if *last == kind => run.push(c),
            _ => runs.push((kind, c.to_string())),
        }
    }
    for (i, (kind, run)) in runs.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| &runs[i]);
        if *kind == Kind::Unspaced {
            cut_unspaced(run, before.is_some_and(|(kind, _)| *kind == Kind::Digits), phrases, pieces);
            continue;
        }
        let glued = before.is_some_and(|(other, text)| {
            let (letters, after_number) = if *kind == Kind::Letters { (run, true) } else { (text, i >= 2) };
            let known = || {
                phrases.iter().any(|p| {
                    (if after_number { p.is_unit() || p.is_small() } else { letters.len() >= 3 })
                        && p.fit(std::slice::from_ref(letters)).is_some()
                })
            };
            *other != Kind::Unspaced && letters.is_ascii() && !known()
        });
        match pieces.last_mut() {
            Some(last) if glued => last.push_str(run),
            _ => pieces.push(run.clone()),
        }
    }
}

impl Phrase {
    /// What may stand glued to a number, besides its unit.
    fn is_small(&self) -> bool {
        matches!(self.meaning, Meaning::Am | Meaning::Pm | Meaning::Noise)
    }
}

/// Finds the known words in a run without spaces. What is left between them stays together.
fn cut_unspaced(run: &str, mut after_number: bool, phrases: &[&Phrase], pieces: &mut Vec<String>) {
    let (mut rest, mut unknown, mut after_unit) = (run, String::new(), false);
    while let Some(first) = rest.chars().next() {
        let fits = |phrase: &&&Phrase| {
            let word = &phrase.words[0];
            // A single sign is a part of many other words.
            let clear = letters(word) > 1
                || word == run
                || phrase.meaning == Meaning::Noise
                || after_number && phrase.is_unit()
                || after_unit && phrase.meaning == Meaning::AndHalf;
            phrase.words.len() == 1 && rest.starts_with(word.as_str()) && clear
        };
        let best = phrases.iter().filter(fits).max_by_key(|phrase| phrase.words[0].len());
        if let Some(phrase) = best {
            if !unknown.is_empty() {
                pieces.push(std::mem::take(&mut unknown));
            }
            pieces.push(phrase.words[0].clone());
            rest = &rest[phrase.words[0].len()..];
        } else {
            unknown.push(first);
            rest = &rest[first.len_utf8()..];
        }
        after_unit = best.is_some_and(|phrase| phrase.is_unit());
        after_number = false;
    }
    if !unknown.is_empty() {
        pieces.push(unknown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_list_can_be_read() {
        for language in Language::ALL {
            let file: File =
                serde_json::from_str(language.words()).unwrap_or_else(|error| panic!("{}: {error}", language.code()));
            for key in file.more.keys() {
                assert!(Language::Turkish.texts().contains_key(key), "{}: nothing is called {key}", language.code());
            }
        }
    }

    #[test]
    fn words_are_cut_apart() {
        let pieces = |text: &str| read(text).into_iter().map(|token| token.words.join(" ")).collect::<Vec<_>>();
        assert_eq!(pieces("2h30"), ["2", "h", "30"]);
        assert_eq!(pieces("45min"), ["45", "min"]);
        assert_eq!(pieces("Volume 1,5%"), ["volume", "1.5"]);
        assert_eq!(pieces("7zip mp3 h264"), ["7zip", "mp3", "h264"]);
        assert_eq!(pieces("shut down at 23:30"), ["shut down", "at", "23:30"]);
    }
}
