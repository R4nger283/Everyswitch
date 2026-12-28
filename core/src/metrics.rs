//! How busy the computer is: processor, memory, graphics card and network.

use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Instant;

use serde::Serialize;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::{gpu, win};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reading {
    /// Percent.
    pub cpu: f64,
    pub memory_used: u64,
    pub memory_total: u64,
    pub gpu: Option<gpu::Reading>,
    /// Bytes per second.
    pub download: f64,
    pub upload: f64,
}

#[derive(Default)]
struct Before {
    idle: u64,
    total: u64,
    network: Option<(Instant, u64, u64)>,
}

static BEFORE: LazyLock<Mutex<Before>> = LazyLock::new(Mutex::default);

/// Processor and network use are measured since the last call.
pub fn read() -> Reading {
    let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
    let (idle, total) = processor_times();
    let passed = total.saturating_sub(before.total);
    let cpu = if before.total == 0 || passed == 0 {
        0.0
    } else {
        100.0 * (1.0 - idle.saturating_sub(before.idle) as f64 / passed as f64)
    };
    (before.idle, before.total) = (idle, total);

    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut memory) };

    let (now, (received, sent)) = (Instant::now(), network_bytes());
    let speeds = before.network.map(|(time, old_received, old_sent)| {
        let seconds = (now - time).as_secs_f64().max(0.1);
        (received.saturating_sub(old_received) as f64 / seconds, sent.saturating_sub(old_sent) as f64 / seconds)
    });
    before.network = Some((now, received, sent));
    let (download, upload) = speeds.unwrap_or_default();

    Reading {
        cpu: cpu.clamp(0.0, 100.0),
        memory_used: memory.ullTotalPhys - memory.ullAvailPhys,
        memory_total: memory.ullTotalPhys,
        gpu: gpu::read(),
        download,
        upload,
    }
}

/// Idle time and all time of the processors since the start.
fn processor_times() -> (u64, u64) {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    // The kernel time already includes the idle time.
    (win::ticks(idle), win::ticks(kernel) + win::ticks(user))
}

/// Bytes received and sent by the adapters that are hardware, so that a VPN doesn't count the same bytes again.
fn network_bytes() -> (u64, u64) {
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return (0, 0);
        }
        let rows = std::slice::from_raw_parts((&raw const (*table).Table).cast::<MIB_IF_ROW2>(), (*table).NumEntries as usize);
        let counts = |row: &&MIB_IF_ROW2| {
            row.InterfaceAndOperStatusFlags._bitfield & (HARDWARE | FILTER) == HARDWARE && row.OperStatus == IfOperStatusUp
        };
        let sum = rows.iter().filter(counts).fold((0, 0), |(i, o), row| (i + row.InOctets, o + row.OutOctets));
        FreeMibTable(table.cast());
        sum
    }
}
