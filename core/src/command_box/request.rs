//! Takes a request apart: what to do, to how much, and when.

use super::words::{self, Meaning, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    On,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Time {
    In(u64),
    At { seconds: u64, hour: u32, minute: u32 },
}

#[derive(Debug, Default)]
pub struct Request {
    /// What is left without the number, the time and small words.
    pub tokens: Vec<Token>,
    pub number: Option<f64>,
    pub time: Option<Time>,
}

impl Request {
    /// `now` is the second of the day.
    pub fn read(input: &str, now: u64) -> Self {
        let (time, rest) = read_time(&words::read(input), now);
        let mut request = Self { time, ..Self::default() };
        for token in rest {
            match token.number() {
                Some(number) if request.number.is_none() => request.number = Some(number),
                _ if token.is_any(&[Meaning::Noise, Meaning::In]) => {}
                _ => request.tokens.push(token),
            }
        }
        request
    }

    pub fn has(&self, meaning: Meaning) -> bool {
        self.tokens.iter().any(|token| token.is(meaning))
    }

    /// Nothing but these, or nothing at all.
    pub fn is_only(&self, meanings: &[Meaning]) -> bool {
        self.tokens.iter().all(|token| token.is_any(meanings))
    }

    pub fn verb(&self) -> Option<Verb> {
        self.tokens.iter().rev().find_map(|token| match token {
            token if token.is(Meaning::On) => Some(Verb::On),
            token if token.is(Meaning::Off) => Some(Verb::Off),
            _ => None,
        })
    }

    /// The words that can belong to a name.
    pub fn words(&self) -> Vec<&String> {
        self.tokens
            .iter()
            .filter(|token| !token.is_any(&[Meaning::On, Meaning::Off]))
            .flat_map(|token| &token.words)
            .collect()
    }
}

/// What has a time of its own. "At 5" alone could also be a volume.
const LATER: &[Meaning] = &[
    Meaning::Off,
    Meaning::ShutDown,
    Meaning::Restart,
    Meaning::Sleep,
    Meaning::Hibernate,
    Meaning::Lock,
    Meaning::SignOut,
];

/// Finds "45 min", "1.5 hours", "half an hour", "23:30" or "at 5" and gives back the other words.
fn read_time(tokens: &[Token], now: u64) -> (Option<Time>, Vec<Token>) {
    let is = |at: usize, meaning| tokens.get(at).is_some_and(|token| token.is(meaning));
    let unit = |at: usize| match tokens.get(at)? {
        token if token.is(Meaning::Second) => Some(1.0),
        token if token.is(Meaning::Minute) => Some(60.0),
        token if token.is(Meaning::Hour) => Some(3600.0),
        _ => None,
    };
    let amount = |at: usize| match tokens.get(at)? {
        token if token.is(Meaning::Half) => Some(0.5),
        token if token.is(Meaning::One) || token.is(Meaning::In) && unit(at + 1).is_some() => Some(1.0),
        token => token.number(),
    };
    let whole =
        |at: usize| tokens.get(at).and_then(Token::number).filter(|n| n.fract() == 0.0 && *n < 60.0).map(|n| n as u32);
    let has_action = tokens.iter().any(|token| token.is_any(LATER));

    let (mut rest, mut seconds, mut clock, mut afternoon) = (Vec::new(), 0.0, None, None);
    let mut i = 0;
    while i < tokens.len() {
        let at = is(i, Meaning::At);
        let start = i + usize::from(at);
        // Written like "05:00" there is only one five o'clock.
        let exact = |hour: u32| hour > 12 || tokens[start].words[0].starts_with('0');
        let after = |i: usize| i + usize::from(is(i, Meaning::Clock));
        if let Some((hour, minute)) = tokens.get(start).and_then(|token| token.clock(at || is(start + 1, Meaning::Clock))) {
            clock = Some((hour, minute, exact(hour)));
            i = after(start + 1);
        } else if let Some(hour) =
            whole(start).filter(|_| is(start + 1, Meaning::Clock) || at && is(start + 1, Meaning::Hour))
        {
            // "23 Uhr 30", "23 h 30"
            i = start + 2;
            let minute = whole(i).inspect(|_| i += 1 + usize::from(is(i + 1, Meaning::Minute)));
            let half = minute.is_none() && is(i, Meaning::AndHalf);
            i += usize::from(half);
            clock = Some((hour, minute.unwrap_or(if half { 30 } else { 0 }), exact(hour)));
        } else if let Some(hour) = whole(start).filter(|_| at && has_action && unit(start + 1).is_none()) {
            clock = Some((hour, 0, exact(hour)));
            i = start + 1;
        } else if let (Some(n), true, Some(size)) = (amount(i), is(i + 1, Meaning::AndHalf), unit(i + 2)) {
            seconds += (n + 0.5) * size;
            i += 3;
        } else if let (Some(n), Some(size)) = (amount(i), unit(i + 1)) {
            seconds += n * size;
            i += 2;
            if is(i, Meaning::AndHalf) {
                seconds += size / 2.0;
                i += 1;
            } else if let Some(minutes) = whole(i).filter(|_| size == 3600.0 && unit(i + 1).is_none()) {
                // "2h30"
                seconds += f64::from(minutes) * 60.0;
                i += 1;
            }
        } else if is(i, Meaning::HalfHour) {
            seconds += 1800.0;
            i += 1;
        } else if is(i, Meaning::Am) || is(i, Meaning::Pm) {
            afternoon = Some(is(i, Meaning::Pm));
            i += 1;
        } else {
            rest.push(tokens[i].clone());
            i += 1;
        }
    }
    let time = match (clock, afternoon) {
        (Some((hour, minute, _)), Some(afternoon)) if hour < 24 && minute < 60 => {
            Some(next_time(if hour > 12 { hour } else { hour % 12 + if afternoon { 12 } else { 0 } }, minute, true, now))
        }
        (Some((hour, minute, exact)), None) if hour < 24 && minute < 60 => Some(next_time(hour, minute, exact, now)),
        _ if seconds > 0.0 => Some(Time::In(seconds as u64)),
        _ => None,
    };
    (time, rest)
}

/// "At 5" means whichever five o'clock comes next, unless it is written in a way that leaves no doubt.
fn next_time(hour: u32, minute: u32, exact: bool, now: u64) -> Time {
    const DAY: u64 = 24 * 3600;
    let until = |hour: u32| (u64::from(hour) * 3600 + u64::from(minute) * 60 + DAY - now % DAY) % DAY;
    let hour = if exact || until(hour) <= until((hour + 12) % 24) { hour } else { (hour + 12) % 24 };
    let seconds = until(hour);
    // The minute that is running right now means tomorrow.
    Time::At { seconds: if seconds < 10 { seconds + DAY } else { seconds }, hour, minute }
}
