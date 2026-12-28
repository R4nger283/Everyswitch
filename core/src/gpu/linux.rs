//! NVIDIA cards tell through their driver, AMD cards through files of the kernel.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use super::Reading;
use super::nvidia::Nvidia;
use crate::linux::{line, number};

enum Source {
    Nvidia(Nvidia),
    Files { card: PathBuf, sensors: Option<PathBuf>, name: String },
    None,
}

static SOURCE: LazyLock<Source> = LazyLock::new(|| {
    if let Some(nvidia) = nvidia() {
        return Source::Nvidia(nvidia);
    }
    // The card with the most memory of its own, if there are two.
    let cards = std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten().map(|entry| entry.path().join("device"));
    let card = cards
        .filter(|card| card.join("gpu_busy_percent").exists())
        .max_by_key(|card| number(card.join("mem_info_vram_total")));
    card.map_or(Source::None, |card| {
        let sensors = std::fs::read_dir(card.join("hwmon")).into_iter().flatten().flatten().next().map(|entry| entry.path());
        let name = line(card.join("product_name")).unwrap_or_default();
        Source::Files { card, sensors, name }
    })
});

fn nvidia() -> Option<Nvidia> {
    unsafe {
        let library = libc::dlopen(c"libnvidia-ml.so.1".as_ptr(), libc::RTLD_NOW);
        if library.is_null() {
            return None;
        }
        Nvidia::open(|name| {
            Some(libc::dlsym(library, name.as_ptr()).cast_const()).filter(|address: &*const c_void| !address.is_null())
        })
    }
}

pub fn read() -> Option<Reading> {
    match &*SOURCE {
        Source::Nvidia(nvidia) => unsafe { nvidia.read() },
        Source::Files { card, sensors, name } => files(card, sensors.as_deref(), name),
        Source::None => None,
    }
}

fn files(card: &Path, sensors: Option<&Path>, name: &str) -> Option<Reading> {
    let sensor = |file: &str| sensors.and_then(|folder| number(folder.join(file)));
    Some(Reading {
        name: name.to_owned(),
        load: number(card.join("gpu_busy_percent"))?.min(100) as u32,
        temperature: sensor("temp1_input").map(|t| (t / 1000) as u32),
        memory_used: number(card.join("mem_info_vram_used")),
        memory_total: number(card.join("mem_info_vram_total")),
        watts: sensor("power1_average").or_else(|| sensor("power1_input")).map(|w| (w / 1_000_000) as u32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_that_is_made_up() {
        let folder = std::env::temp_dir().join(format!("everyswitch-card-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("hwmon")).unwrap();
        for (file, value) in [
            ("gpu_busy_percent", "37\n"),
            ("mem_info_vram_used", "1000"),
            ("mem_info_vram_total", "4000"),
            ("hwmon/temp1_input", "58000"),
            ("hwmon/power1_average", "96000000"),
        ] {
            std::fs::write(folder.join(file), value).unwrap();
        }
        let reading = files(&folder, Some(&folder.join("hwmon")), "Radeon").unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((reading.load, reading.temperature, reading.watts), (37, Some(58), Some(96)));
        assert_eq!((reading.memory_used, reading.memory_total), (Some(1000), Some(4000)));
    }
}
