//! Scan history: one small line per finished scan of the same set of folders (when, how many files,
//! how many bytes, how much space duplicates hold), so the next scan can be compared with the ones
//! before it and with what was archived in between. Numbers only: no file names are kept here.

use crate::archive::Journal;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How many scans are remembered per set of folders. Older ones are dropped.
pub const MAX_HISTORY: usize = 50;
const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScanRecord {
    pub taken_at: i64,
    pub files: usize,
    pub bytes: u64,
    /// Bytes held by duplicate copies at that time.
    pub wasted: u64,
}

/// One row for the screen: a scan, how it differs from the scan before it, and what was archived in between.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct HistoryRow {
    pub taken_at: i64,
    pub files: usize,
    pub bytes: u64,
    pub wasted: u64,
    /// `None` for the oldest scan (nothing to compare with).
    pub files_delta: Option<i64>,
    pub bytes_delta: Option<i64>,
    pub wasted_delta: Option<i64>,
    /// Files and bytes that went into the archive after the previous scan and up to this one.
    pub archived_files: usize,
    pub archived_bytes: u64,
}

/// A stable file for the set of scanned folders (the same naming idea as the change snapshots).
pub fn history_file(dir: &Path, roots: &[PathBuf]) -> PathBuf {
    let mut keys: Vec<String> = roots.iter().map(|r| crate::platform::comparable(r).to_string_lossy().to_lowercase()).collect();
    keys.sort();
    keys.dedup();
    let h = blake3::hash(keys.join("\n").as_bytes());
    dir.join("history").join(format!("{}.json", &h.to_hex()[..16]))
}

/// Oldest first. Anything unreadable, oversized or of the wrong shape reads as "no history".
pub fn load_history(file: &Path) -> Vec<ScanRecord> {
    let Ok(md) = std::fs::metadata(file) else { return Vec::new() };
    if md.len() > MAX_FILE {
        return Vec::new();
    }
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    let mut v: Vec<ScanRecord> = serde_json::from_slice(&bytes).unwrap_or_default();
    v.sort_by_key(|r| r.taken_at);
    if v.len() > MAX_HISTORY {
        v.drain(..v.len() - MAX_HISTORY);
    }
    v
}

/// Add one finished scan. `complete` must be false when some folders could not be read: such a scan
/// would look like a sudden loss of files, so it is not remembered.
static HISTORY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn record_history(file: &Path, rec: ScanRecord, complete: bool) {
    if !complete {
        return;
    }
    let _g = HISTORY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = load_history(file);
    v.push(rec);
    v.sort_by_key(|r| r.taken_at);
    if v.len() > MAX_HISTORY {
        v.drain(..v.len() - MAX_HISTORY);
    }
    if let Ok(b) = serde_json::to_vec(&v) {
        let _ = crate::platform::write_atomic(file, &b);
    }
}

fn delta(new: u64, old: u64) -> i64 {
    (i128::from(new) - i128::from(old)).clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// The batches reduced to the files that came from inside `roots`, so a history only counts what was
/// archived from ITS folders. A batch with no such file is kept with no moves (it counts for nothing).
pub fn batches_within(batches: &[Journal], roots: &[PathBuf]) -> Vec<Journal> {
    batches
        .iter()
        .map(|b| {
            let mut c = b.clone();
            c.moves.retain(|m| roots.iter().any(|r| crate::platform::path_starts_with(&m.from, r)));
            c
        })
        .collect()
}

/// Newest first. Archived batches count between two scans by their own time; undone batches are ignored.
pub fn history_rows(records: &[ScanRecord], batches: &[Journal]) -> Vec<HistoryRow> {
    let mut recs: Vec<&ScanRecord> = records.iter().collect();
    recs.sort_by_key(|r| r.taken_at);
    let mut rows: Vec<HistoryRow> = Vec::with_capacity(recs.len());
    for (i, r) in recs.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| recs[j]);
        let (mut af, mut ab) = (0usize, 0u64);
        if let Some(p) = prev {
            for b in batches.iter().filter(|b| !b.undone && b.created_at > p.taken_at && b.created_at <= r.taken_at) {
                af = af.saturating_add(b.moves.len());
                ab = b.moves.iter().fold(ab, |a, m| a.saturating_add(m.size));
            }
        }
        rows.push(HistoryRow {
            taken_at: r.taken_at,
            files: r.files,
            bytes: r.bytes,
            wasted: r.wasted,
            files_delta: prev.map(|p| (r.files as i128 - p.files as i128).clamp(i64::MIN as i128, i64::MAX as i128) as i64),
            bytes_delta: prev.map(|p| delta(r.bytes, p.bytes)),
            wasted_delta: prev.map(|p| delta(r.wasted, p.wasted)),
            archived_files: af,
            archived_bytes: ab,
        });
    }
    rows.reverse();
    rows
}
