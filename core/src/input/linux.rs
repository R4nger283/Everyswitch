//! Every desktop keeps these in a place of its own, and in other units than Windows.

use super::Number;
use crate::linux::desktop::{Change, mice, plasma, setting};
use crate::linux::{Desktop, desktop};
use crate::{Error, Result, t};

/// 10 is the middle, where the desktops have 0 between -1 and 1.
fn speed_to_number(speed: f64) -> u32 {
    (10.0 + speed * 10.0).round().clamp(1.0, 20.0) as u32
}

fn number_to_speed(number: u32) -> f64 {
    (f64::from(number) - 10.0) / 10.0
}

/// Milliseconds between two letters while a key is held.
fn interval_to_number(interval: f64) -> u32 {
    ((206.0 - interval) / 6.0).round().clamp(0.0, 31.0) as u32
}

fn number_to_interval(number: u32) -> u32 {
    206 - number * 6
}

fn delay_to_number(delay: f64) -> u32 {
    (delay / 250.0 - 1.0).round().clamp(0.0, 3.0) as u32
}

fn number_to_delay(number: u32) -> u32 {
    (number + 1) * 250
}

fn missing() -> Error {
    Error::new(t!("Your system doesn't offer this"))
}

/// The schema and the key of a number, where the desktop uses GSettings.
fn place(name: Number) -> Option<(&'static str, &'static str)> {
    let cinnamon = desktop() == Desktop::Cinnamon;
    let (mouse, keyboard) = if cinnamon {
        ("org.cinnamon.desktop.peripherals.mouse", "org.cinnamon.desktop.peripherals.keyboard")
    } else {
        ("org.gnome.desktop.peripherals.mouse", "org.gnome.desktop.peripherals.keyboard")
    };
    match name {
        _ if !matches!(desktop(), Desktop::Gnome | Desktop::Cinnamon) => None,
        Number::MouseSpeed => Some((mouse, "speed")),
        Number::KeyRepeat => Some((keyboard, "repeat-interval")),
        Number::KeyDelay => Some((keyboard, "delay")),
        Number::WheelLines => None,
    }
}

pub fn number(name: Number) -> Result<u32> {
    let value = if desktop() == Desktop::Plasma {
        let line = |key| plasma("kcminputrc", "Keyboard", key).and_then(|text| text.parse::<f64>().ok());
        match name {
            Number::MouseSpeed => mice().first().and_then(|mouse| mouse.get("pointerAcceleration")),
            Number::KeyRepeat => Some(1000.0 / line("RepeatRate").unwrap_or(25.0).max(1.0)),
            Number::KeyDelay => Some(line("RepeatDelay").unwrap_or(600.0)),
            Number::WheelLines => None,
        }
    } else {
        place(name).and_then(|(schema, key)| setting(schema, key)?.parse().ok())
    };
    let value = value.ok_or_else(missing)?;
    Ok(match name {
        Number::KeyRepeat => interval_to_number(value),
        Number::KeyDelay => delay_to_number(value),
        Number::MouseSpeed | Number::WheelLines => speed_to_number(value),
    })
}

pub fn set_number(name: Number, value: u32) -> Result<()> {
    let (lowest, highest) = name.range();
    let value = value.clamp(lowest, highest);
    if desktop() == Desktop::Plasma {
        let write = |key: &str, value: String| {
            Change::Plasma { file: "kcminputrc".into(), group: "Keyboard".into(), key: key.into(), value: Some(value) }
                .apply()
        };
        return match name {
            Number::MouseSpeed => {
                mice().iter().try_for_each(|mouse| mouse.set("pointerAcceleration", number_to_speed(value)))
            }
            Number::KeyRepeat => write("RepeatRate", format!("{:.2}", 1000.0 / f64::from(number_to_interval(value)))),
            Number::KeyDelay => write("RepeatDelay", number_to_delay(value).to_string()),
            Number::WheelLines => Err(missing()),
        };
    }
    let (schema, key) = place(name).ok_or_else(missing)?;
    let text = match name {
        Number::KeyRepeat => number_to_interval(value).to_string(),
        Number::KeyDelay => number_to_delay(value).to_string(),
        Number::MouseSpeed | Number::WheelLines => format!("{:?}", number_to_speed(value)),
    };
    Change::Setting { schema: schema.into(), key: key.into(), value: text }.apply()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_come_back() {
        for name in Number::ALL {
            let (lowest, highest) = name.range();
            for value in lowest..=highest.min(31) {
                match name {
                    Number::MouseSpeed => assert_eq!(speed_to_number(number_to_speed(value)), value),
                    Number::KeyRepeat => assert_eq!(interval_to_number(number_to_interval(value).into()), value),
                    Number::KeyDelay => assert_eq!(delay_to_number(number_to_delay(value).into()), value),
                    Number::WheelLines => {}
                }
            }
        }
        // What a fresh GNOME has.
        assert_eq!((speed_to_number(0.0), interval_to_number(30.0), delay_to_number(500.0)), (10, 29, 1));
    }
}
