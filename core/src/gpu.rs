//! How busy the graphics card is. NVIDIA cards tell more through their driver; for all others the counters
//! behind Task Manager are used.

use std::ffi::{CStr, c_char, c_void};
use std::sync::LazyLock;

use serde::Serialize;
use windows::Win32::Graphics::Gdi::{DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, EnumDisplayDevicesW};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::{PCSTR, PCWSTR, s, w};

use crate::win;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    pub name: String,
    /// Percent.
    pub load: u32,
    pub temperature: Option<u32>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub watts: Option<u32>,
}

enum Source {
    Nvidia(Nvidia),
    Counters(Counters),
    None,
}

static SOURCE: LazyLock<Source> = LazyLock::new(|| unsafe {
    if let Some(nvidia) = Nvidia::open() {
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

// ---- NVIDIA --------------------------------------------------------------------------------

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Load {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    total: u64,
    free: u64,
    used: u64,
}

/// The functions of `nvml.dll`, which comes with the driver.
struct Nvidia {
    device: Handle,
    name: String,
    load: unsafe extern "C" fn(Handle, *mut Load) -> i32,
    memory: unsafe extern "C" fn(Handle, *mut Memory) -> i32,
    temperature: unsafe extern "C" fn(Handle, i32, *mut u32) -> i32,
    power: unsafe extern "C" fn(Handle, *mut u32) -> i32,
}
// The handle is only a name for the card; NVIDIA allows calls from any thread.
unsafe impl Send for Nvidia {}
unsafe impl Sync for Nvidia {}

impl Nvidia {
    unsafe fn open() -> Option<Self> {
        let library = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        /// `F` has to be the real type of the function.
        unsafe fn function<F: Copy>(library: windows::Win32::Foundation::HMODULE, name: PCSTR) -> Option<F> {
            GetProcAddress(library, name).map(|address| std::mem::transmute_copy(&address))
        }
        let start: unsafe extern "C" fn() -> i32 = function(library, s!("nvmlInit_v2"))?;
        let first: unsafe extern "C" fn(u32, *mut Handle) -> i32 = function(library, s!("nvmlDeviceGetHandleByIndex_v2"))?;
        let name: unsafe extern "C" fn(Handle, *mut c_char, u32) -> i32 = function(library, s!("nvmlDeviceGetName"))?;
        let mut device = std::ptr::null_mut();
        if start() != 0 || first(0, &mut device) != 0 {
            return None;
        }
        let mut text: [c_char; 96] = [0; 96];
        name(device, text.as_mut_ptr(), text.len() as u32);
        Some(Self {
            device,
            name: CStr::from_ptr(text.as_ptr()).to_string_lossy().into_owned(),
            load: function(library, s!("nvmlDeviceGetUtilizationRates"))?,
            memory: function(library, s!("nvmlDeviceGetMemoryInfo"))?,
            temperature: function(library, s!("nvmlDeviceGetTemperature"))?,
            power: function(library, s!("nvmlDeviceGetPowerUsage"))?,
        })
    }

    unsafe fn read(&self) -> Option<Reading> {
        let (mut load, mut memory, mut temperature, mut milliwatts) = (Load::default(), Memory::default(), 0, 0);
        if (self.load)(self.device, &mut load) != 0 {
            return None;
        }
        let memory_known = (self.memory)(self.device, &mut memory) == 0;
        Some(Reading {
            name: self.name.clone(),
            load: load.gpu,
            temperature: ((self.temperature)(self.device, 0, &mut temperature) == 0).then_some(temperature),
            memory_used: memory_known.then_some(memory.used),
            memory_total: memory_known.then_some(memory.total),
            watts: ((self.power)(self.device, &mut milliwatts) == 0).then_some(milliwatts / 1000),
        })
    }
}

// ---- all others ----------------------------------------------------------------------------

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
            memory_used: sum(self.memory).map(|bytes| bytes as u64),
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
