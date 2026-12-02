//! Progress reporting and cancellation for long scans.
//!
//! A `ScanControl` is shared (wrap it in `Arc`) between the thread doing the scan and
//! whoever shows progress / presses Cancel. It is just a handful of atomics, so
//! reading it never blocks the scan.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::Relaxed};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    Walking,
    HashingQuick,
    HashingFull,
    Analyzing,
    Done,
    Images,
}

impl Phase {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Phase::Walking,
            2 => Phase::HashingQuick,
            3 => Phase::HashingFull,
            4 => Phase::Analyzing,
            5 => Phase::Done,
            6 => Phase::Images,
            _ => Phase::Idle,
        }
    }
}

/// Returned when a scan stopped early because cancel was requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "scan cancelled")
    }
}
impl std::error::Error for Cancelled {}

#[derive(Debug, Default)]
pub struct ScanControl {
    cancelled: AtomicBool,
    phase: AtomicU8,
    files_found: AtomicU64,
    done: AtomicU64,
    total: AtomicU64,
    bytes_done: AtomicU64,
    bytes_total: AtomicU64,
}

/// A point-in-time copy of the counters, safe to send to a UI.
#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub phase: Phase,
    /// Files discovered so far by the walk.
    pub files_found: u64,
    /// Files handled / to handle in the current hashing phase.
    pub done: u64,
    pub total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub cancelled: bool,
}

impl ScanControl {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the scan to stop as soon as it can (within one 1 MiB read per worker).
    pub fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }

    pub fn snapshot(&self) -> Progress {
        Progress {
            phase: Phase::from_u8(self.phase.load(Relaxed)),
            files_found: self.files_found.load(Relaxed),
            done: self.done.load(Relaxed),
            total: self.total.load(Relaxed),
            bytes_done: self.bytes_done.load(Relaxed),
            bytes_total: self.bytes_total.load(Relaxed),
            cancelled: self.is_cancelled(),
        }
    }

    pub fn set_phase(&self, p: Phase) {
        self.phase.store(p as u8, Relaxed);
    }
    /// Start a hashing phase with known totals; resets the per-phase counters.
    pub(crate) fn begin_phase(&self, p: Phase, total: u64, bytes_total: u64) {
        self.done.store(0, Relaxed);
        self.bytes_done.store(0, Relaxed);
        self.total.store(total, Relaxed);
        self.bytes_total.store(bytes_total, Relaxed);
        self.set_phase(p);
    }
    pub(crate) fn add_found(&self, n: u64) {
        self.files_found.fetch_add(n, Relaxed);
    }
    pub(crate) fn add_done(&self, n: u64) {
        self.done.fetch_add(n, Relaxed);
    }
    pub(crate) fn add_bytes(&self, n: u64) {
        self.bytes_done.fetch_add(n, Relaxed);
    }
}
