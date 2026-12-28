//! What the kernel counts since it was started.

use std::fs::read_to_string;
use std::path::Path;

/// Idle time and all time of the processors since the start.
pub fn processor_times() -> (u64, u64) {
    let text = read_to_string("/proc/stat").unwrap_or_default();
    // user, nice, system, idle, waiting for the disk, two kinds of interrupts, taken by the host
    let times: Vec<u64> =
        text.lines().next().unwrap_or_default().split_whitespace().skip(1).take(8).filter_map(|n| n.parse().ok()).collect();
    (times.iter().skip(3).take(2).sum(), times.iter().sum())
}

/// The memory in use and all of it.
pub fn memory() -> (u64, u64) {
    let text = read_to_string("/proc/meminfo").unwrap_or_default();
    let of = |name: &str| {
        let line = text.lines().find(|line| line.split(':').next() == Some(name));
        line.and_then(|line| line.split_whitespace().nth(1)).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) * 1024
    };
    let total = of("MemTotal");
    (total.saturating_sub(of("MemAvailable")), total)
}

/// Bytes received and sent by the adapters that are hardware, so that a VPN doesn't count the same bytes again.
pub fn network_bytes() -> (u64, u64) {
    let text = read_to_string("/proc/net/dev").unwrap_or_default();
    text.lines().filter_map(|line| line.split_once(':')).fold((0, 0), |sum, (name, numbers)| {
        if !Path::new("/sys/class/net").join(name.trim()).join("device").exists() {
            return sum;
        }
        let numbers: Vec<u64> = numbers.split_whitespace().filter_map(|n| n.parse().ok()).collect();
        (sum.0 + numbers.first().unwrap_or(&0), sum.1 + numbers.get(8).unwrap_or(&0))
    })
}
