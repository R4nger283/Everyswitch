//! NVIDIA cards tell more through their driver; for all others the counters behind Task Manager are used.

use std::ffi::c_void;
use std::sync::LazyLock;

use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, EnumDisplayDevicesW};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::{PCSTR, PCWSTR, w};

use super::Reading;
use super::nvidia::Nvidia;
use crate::win;

enum Source {
    Nvidia(Nvidia),
    Counters(Counters),
    None,
}

static SOURCE: LazyLock<Source> = LazyLock::new(|| unsafe {
    if let Some(nvidia) = nvidia() {
        Source::Nvidia(nvidia)
    } else if let Some(counters) = Counters::open() {
        Source::Counters(counters)
    } else {
        Source::None
    }
});

pub fn read() -> Option<Reading> {
    match &*SOURCE {
        Source::Nvidia(nvidia) => unsafe { nvidia.read() },
        Source::Counters(counters) => unsafe { counters.read() },
        Source::None => None,
    }
}

fn nvidia() -> Option<Nvidia> {
    unsafe {
        let library = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        Nvidia::open(|name| GetProcAddress(library, PCSTR(name.as_ptr().cast())).map(|address| address as *const c_void))
    }
}

struct Counters {
    query: PDH_HQUERY,
    load: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    name: String,
}

// These functions of Windows may be called from any thread.
unsafe impl Send for Counters {}

unsafe impl Sync for Counters {}

impl Counters {
    unsafe fn open() -> Option<Self> {
        let (mut query, mut load, mut memory) = (PDH_HQUERY::default(), PDH_HCOUNTER::default(), PDH_HCOUNTER::default());
        let ready = PdhOpenQueryW(PCWSTR::null(), 0, &mut query) == 0
            && PdhAddEnglishCounterW(query, w!(r"\GPU Engine(*engtype_3D)\Utilization Percentage"), 0, &mut load) == 0
            && PdhAddEnglishCounterW(query, w!(r"\GPU Adapter Memory(*)\Dedicated Usage"), 0, &mut memory) == 0;
        if !ready {
            return None;
        }
        // The load is a difference between two readings; this is the first one.
        PdhCollectQueryData(query);
        Some(Self { query, load, memory, name: main_card() })
    }

    unsafe fn read(&self) -> Option<Reading> {
        if PdhCollectQueryData(self.query) != 0 {
            return None;
        }
        Some(Reading {
            name: self.name.clone(),
            load: sum(self.load)?.round().clamp(0.0, 100.0) as u32,
            temperature: None,
            // A card without memory of its own always says 0.
            memory_used: sum(self.memory).filter(|bytes| *bytes > 0.0).map(|bytes| bytes as u64),
            memory_total: None,
            watts: None,
        })
    }
}

/// There is one value for every program that uses the card.
unsafe fn sum(counter: PDH_HCOUNTER) -> Option<f64> {
    let (mut size, mut count) = (0u32, 0u32);
    PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
    let mut buffer = win::Buffer::new(size as usize);
    let items = buffer.ptr::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    if size == 0 || PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
        return None;
    }
    let values = std::slice::from_raw_parts(items, count as usize);
    Some(values.iter().filter(|v| v.FmtValue.CStatus == 0).map(|v| v.FmtValue.Anonymous.doubleValue).sum())
}

fn main_card() -> String {
    let device = |i| {
        let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut device, 0) }.as_bool().then_some(device)
    };
    let main = (0..).map_while(device).find(|d| d.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE));
    main.map(|d| win::text(&d.DeviceString)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both ways work on a computer with an NVIDIA card; elsewhere only the counters do.
    #[test]
    fn counters_answer_where_there_is_a_card() {
        let Some(counters) = (unsafe { Counters::open() }) else { return };
        std::thread::sleep(std::time::Duration::from_millis(300));
        if let Some(reading) = unsafe { counters.read() } {
            assert!(reading.load <= 100 && !reading.name.is_empty());
        }
    }
}
