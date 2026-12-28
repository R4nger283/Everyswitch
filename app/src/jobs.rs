//! Long work that can be stopped, by name.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

static RUNNING: Mutex<BTreeMap<&str, Arc<AtomicBool>>> = Mutex::new(BTreeMap::new());

/// The flag the work has to look at. Older work of the same name is stopped.
pub fn begin(name: &'static str) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    let older = RUNNING.lock().unwrap_or_else(PoisonError::into_inner).insert(name, flag.clone());
    if let Some(older) = older {
        older.store(true, Ordering::Relaxed);
    }
    flag
}

pub fn stop(name: &str) {
    if let Some(flag) = RUNNING.lock().unwrap_or_else(PoisonError::into_inner).get(name) {
        flag.store(true, Ordering::Relaxed);
    }
}

/// Does something again and again, on a thread of its own, until it is dropped.
pub struct Repeating {
    _stop: Sender<()>,
}

impl Repeating {
    pub fn start(interval: Duration, mut work: impl FnMut() + Send + 'static) -> Self {
        let (stop, stopped) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            loop {
                work();
                if stopped.recv_timeout(interval) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
            }
        });
        Self { _stop: stop }
    }
}
