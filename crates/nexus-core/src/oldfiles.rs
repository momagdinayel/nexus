//! Big files nobody has touched for a long time. Read-only: only names, sizes and dates are used.

use crate::noise::is_noise;
use crate::walk::FileEntry;
use serde::Serialize;

/// The most files one answer lists. The totals still count every match.
pub const MAX_OLD_LISTED: usize = 500;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct OldFile {
    pub path: std::path::PathBuf,
    pub size: u64,
    pub mtime: i64,
    pub age_days: u64,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct OldReport {
    /// Biggest first, at most `MAX_OLD_LISTED`.
    pub files: Vec<OldFile>,
    /// How many files match in all (can be more than `files.len()`).
    pub total: usize,
    pub total_bytes: u64,
    /// Files that were big enough but have no usable date, so their age is unknown. Never listed as "old".
    pub unknown_age: usize,
}

/// Files of at least `min_bytes` whose last change is at least `min_days` days before `now`.
/// A missing date (0) is never called old; a date in the future counts as age 0.
pub fn find_old_large(files: &[FileEntry], now: i64, min_bytes: u64, min_days: u64) -> OldReport {
    let mut rep = OldReport::default();
    let mut hits: Vec<OldFile> = Vec::new();
    for f in files {
        if f.size < min_bytes || is_noise(&f.path) {
            continue;
        }
        if f.mtime <= 0 {
            rep.unknown_age += 1;
            continue;
        }
        let secs = (now as i128 - f.mtime as i128).max(0);
        let age_days = (secs / 86_400).min(u64::MAX as i128) as u64;
        if age_days < min_days {
            continue;
        }
        rep.total += 1;
        rep.total_bytes = rep.total_bytes.saturating_add(f.size);
        hits.push(OldFile { path: f.path.clone(), size: f.size, mtime: f.mtime, age_days });
    }
    hits.sort_by(|a, b| b.size.cmp(&a.size).then(a.path.cmp(&b.path)));
    hits.truncate(MAX_OLD_LISTED);
    rep.files = hits;
    rep
}
