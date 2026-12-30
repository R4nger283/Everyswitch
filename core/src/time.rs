//! What time it is.

use std::time::{SystemTime, UNIX_EPOCH};

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// "07:05" for minutes since midnight.
pub fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// Seconds since midnight, by the clock on the wall.
#[cfg(windows)]
pub fn second_of_the_day() -> u64 {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    u64::from(now.wHour) * 3600 + u64::from(now.wMinute) * 60 + u64::from(now.wSecond)
}

/// Seconds since midnight, by the clock on the wall.
#[cfg(target_os = "linux")]
pub fn second_of_the_day() -> u64 {
    let seconds = (now_ms() / 1000) as libc::time_t;
    let mut now: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&seconds, &mut now) };
    (now.tm_hour * 3600 + now.tm_min * 60 + now.tm_sec).max(0) as u64
}
