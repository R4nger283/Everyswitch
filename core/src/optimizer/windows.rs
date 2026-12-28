//! What only Windows tells: how fast the memory runs, and which graphics card the monitor is plugged into.

use std::path::PathBuf;

use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

use super::{Finding, GB, Remedy, finding};
use crate::{debloat, power, t, tweaks, win};

pub fn root() -> PathBuf {
    win::windows_folder().ancestors().last().map(PathBuf::from).unwrap_or_default()
}

/// Two things that nobody notices, and that cost a lot of speed in games. In a laptop both are as they have to be.
pub fn hardware() -> Vec<Finding> {
    if power::has_battery() { Vec::new() } else { cable().into_iter().chain(memory_speed()).collect() }
}

struct Card {
    name: String,
    memory: u64,
    has_monitor: bool,
}

fn cards() -> Vec<Card> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
    let adapters = (0..).map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok());
    let read = |adapter: windows::Win32::Graphics::Dxgi::IDXGIAdapter1| {
        let about = unsafe { adapter.GetDesc1() }.ok()?;
        let is_real = about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0;
        is_real.then(|| Card {
            name: win::text(&about.Description),
            memory: about.DedicatedVideoMemory as u64,
            has_monitor: unsafe { adapter.EnumOutputs(0) }.is_ok(),
        })
    };
    adapters.filter_map(read).collect()
}

/// A computer with two graphics cards has plugs for both. Many monitors hang on the slow one.
fn cable() -> Option<Finding> {
    let cards = cards();
    let used = cards.iter().filter(|card| card.has_monitor).max_by_key(|card| card.memory)?;
    let strongest = cards.iter().max_by_key(|card| card.memory)?;
    if cards.len() < 2 || strongest.memory < 2 * GB {
        return None;
    }
    let good = strongest.has_monitor || used.memory > strongest.memory / 2;
    let detail = if good {
        t!("Plugged into {0}", used.name)
    } else {
        t!("Plugged into {0}, while {1} has nothing to do. Put the cable into the other card", used.name, strongest.name)
    };
    Some(Finding { name: t!("Monitor cable"), detail, good, remedy: None })
}

fn memory_speed() -> Option<Finding> {
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
    let mut table = vec![0; size as usize];
    unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut table)) };
    // Windows puts 8 bytes of its own in front.
    let modules = memory_modules(table.get(8..)?);
    // All of them run as fast as the slowest.
    let (possible, now) = (modules.iter().map(|m| m.0).min()?, modules.iter().map(|m| m.1).min()?);
    let good = possible <= now + 100;
    let detail = if good {
        t!("{0} MT/s, the most it can do", now)
    } else {
        t!("{0} MT/s now, {1} MT/s are possible. Look for XMP or EXPO in the BIOS settings", now, possible)
    };
    Some(finding(t!("Memory speed"), detail, good, Remedy::Page { page: "power" }))
}

/// What each module can do and what it is set to, from the table in which the BIOS describes the computer.
fn memory_modules(table: &[u8]) -> Vec<(u32, u32)> {
    const MEMORY_DEVICE: u8 = 17;
    let mut modules = Vec::new();
    let mut rest = table;
    while let [kind, length, ..] = *rest {
        let Some(fields) = rest.get(..usize::from(length).max(4)) else { break };
        let number = |at: usize| Some(u32::from(u16::from_le_bytes([*fields.get(at)?, *fields.get(at + 1)?])));
        // An empty slot has no size. 0xFFFF means that the number is somewhere else.
        let is_known = |speed: &u32| *speed > 0 && *speed < 0xFFFF;
        if kind == MEMORY_DEVICE && number(0x0C).is_some_and(|size| size > 0) {
            modules.extend(number(0x15).filter(is_known).zip(number(0x20).filter(is_known)));
        }
        // Behind the fields come texts, and two zeros end them.
        let texts = &rest[fields.len()..];
        let Some(end) = texts.windows(2).position(|pair| pair == [0, 0]) else { break };
        rest = &texts[end + 2..];
    }
    modules
}

/// What the page about bloat has to offer.
pub fn bloat() -> Vec<Finding> {
    let to_page = || Remedy::Page { page: "debloat" };
    let names: Vec<String> = debloat::apps().into_iter().filter(|app| app.recommended).map(|app| app.name).collect();
    let detail = if names.is_empty() { t!("Nothing left to remove") } else { names.join(", ") };
    let apps = finding(t!("Apps hardly anybody needs"), detail, names.is_empty(), to_page());

    let switches: Vec<_> = tweaks::rows().into_iter().filter(|row| row.bloat).collect();
    let on = switches.iter().filter(|row| row.value == Some(1)).count();
    let detail = t!("Switched on: {0} of {1}", on, switches.len());
    vec![apps, finding(t!("Ads and tracking"), detail, on == 0, to_page())]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One entry of the table: its kind, its fields and its texts.
    fn entry(kind: u8, fields: &[(usize, u16)], length: usize, texts: &[u8]) -> Vec<u8> {
        let mut entry = vec![0; length];
        (entry[0], entry[1]) = (kind, length as u8);
        for &(at, value) in fields {
            entry[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        entry.extend(texts);
        entry
    }

    #[test]
    fn memory_modules_are_read() {
        let module =
            |size, possible, now| entry(17, &[(0x0C, size), (0x15, possible), (0x20, now)], 0x28, b"DIMM_A1\0A\0\0");
        let other = entry(16, &[(4, 3)], 0x17, b"\0\0");
        let table =
            [other, module(16384, 3200, 2133), module(0, 0, 0), module(16384, 3600, 2133), entry(127, &[], 4, b"\0\0")];
        assert_eq!(memory_modules(&table.concat()), [(3200, 2133), (3600, 2133)]);
        assert_eq!(memory_modules(&[17, 40, 1]), []);
        assert_eq!(memory_modules(&[17, 0, 0, 0, 0]), []);
        assert_eq!(memory_modules(&[]), []);
    }
}
