//! How busy the computer is: processor, memory, graphics card and network.

#[cfg_attr(windows, path = "metrics/windows.rs")]
#[cfg_attr(target_os = "linux", path = "metrics/linux.rs")]
mod system;

use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Instant;

use serde::Serialize;

use crate::gpu;
use system::{network_bytes, processor_times};

pub use system::memory;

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

    let (now, (received, sent)) = (Instant::now(), network_bytes());
    let speeds = before.network.map(|(time, old_received, old_sent)| {
        let seconds = (now - time).as_secs_f64().max(0.1);
        (received.saturating_sub(old_received) as f64 / seconds, sent.saturating_sub(old_sent) as f64 / seconds)
    });
    before.network = Some((now, received, sent));
    let (download, upload) = speeds.unwrap_or_default();

    let (memory_used, memory_total) = memory();
    Reading { cpu: cpu.clamp(0.0, 100.0), memory_used, memory_total, gpu: gpu::read(), download, upload }
}
