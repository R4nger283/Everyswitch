//! What Windows counts since it was started.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

use crate::win;

/// The memory in use and all of it.
pub fn memory() -> (u64, u64) {
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut memory) };
    (memory.ullTotalPhys - memory.ullAvailPhys, memory.ullTotalPhys)
}

/// Idle time and all time of the processors since the start.
pub fn processor_times() -> (u64, u64) {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    let _ = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    // The kernel time already includes the idle time.
    (win::ticks(idle), win::ticks(kernel) + win::ticks(user))
}

/// Bytes received and sent by the adapters that are hardware, so that a VPN doesn't count the same bytes again.
pub fn network_bytes() -> (u64, u64) {
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return (0, 0);
        }
        let rows =
            std::slice::from_raw_parts((&raw const (*table).Table).cast::<MIB_IF_ROW2>(), (*table).NumEntries as usize);
        let counts = |row: &&MIB_IF_ROW2| {
            row.InterfaceAndOperStatusFlags._bitfield & (HARDWARE | FILTER) == HARDWARE && row.OperStatus == IfOperStatusUp
        };
        let sum = rows.iter().filter(counts).fold((0, 0), |(i, o), row| (i + row.InOctets, o + row.OutOctets));
        FreeMibTable(table.cast());
        sum
    }
}
