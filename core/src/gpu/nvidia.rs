//! NVML, the library that comes with the driver of NVIDIA cards.

use std::ffi::{CStr, c_char, c_void};

use super::Reading;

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

/// The first card and the functions that tell about it.
pub struct Nvidia {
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
    /// `find` looks up a function of the library by its name.
    pub unsafe fn open(find: impl Fn(&CStr) -> Option<*const c_void>) -> Option<Self> {
        /// `F` has to be the real type of the function.
        unsafe fn function<F: Copy>(address: Option<*const c_void>) -> Option<F> {
            address.map(|address| std::mem::transmute_copy(&address))
        }
        let start: unsafe extern "C" fn() -> i32 = function(find(c"nvmlInit_v2"))?;
        let first: unsafe extern "C" fn(u32, *mut Handle) -> i32 = function(find(c"nvmlDeviceGetHandleByIndex_v2"))?;
        let name: unsafe extern "C" fn(Handle, *mut c_char, u32) -> i32 = function(find(c"nvmlDeviceGetName"))?;
        let mut device = std::ptr::null_mut();
        if start() != 0 || first(0, &mut device) != 0 {
            return None;
        }
        let mut text: [c_char; 96] = [0; 96];
        name(device, text.as_mut_ptr(), text.len() as u32);
        Some(Self {
            device,
            name: CStr::from_ptr(text.as_ptr()).to_string_lossy().into_owned(),
            load: function(find(c"nvmlDeviceGetUtilizationRates"))?,
            memory: function(find(c"nvmlDeviceGetMemoryInfo"))?,
            temperature: function(find(c"nvmlDeviceGetTemperature"))?,
            power: function(find(c"nvmlDeviceGetPowerUsage"))?,
        })
    }

    pub unsafe fn read(&self) -> Option<Reading> {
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
