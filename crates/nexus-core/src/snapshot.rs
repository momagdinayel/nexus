//! "What changed since last time": a small record of the previous scan of the same folders, and
//! the difference to the new one. Only large files and per-folder totals are kept, so the record
//! stays small even for a computer with a million files.

use crate::walk::FileEntry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Files at least this big are tracked individually.
pub const LARGE_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_LARGE: usize = 5_000;
const MAX_FOLDERS: usize = 2_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Snapshot {
    pub taken_at: i64,
    pub files: usize,
    pub bytes: u64,
    /// Bytes held by duplicate copies at that time.
    pub wasted: u64,
    pub large: Vec<(PathBuf, u64)>,
    pub folders: Vec<(PathBuf, u64)>,
}

pub fn take_snapshot(files: &[FileEntry], roots: &[PathBuf], wasted: u64, now: i64) -> Snapshot {
    let mut large: Vec<(PathBuf, u64)> =
        files.iter().filter(|f| f.size >= LARGE_FILE_BYTES).map(|f| (f.path.clone(), f.size)).collect();
    large.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    large.truncate(MAX_LARGE);
    // Every first-level folder (not only the biggest 50), so growth in a small one is seen too.
    let mut all: HashMap<PathBuf, u64> = HashMap::new();
    for f in files {
        let root = roots.iter().filter(|r| crate::platform::path_starts_with(&f.path, r)).max_by_key(|r| r.components().count());
        let Some(root) = root else { continue };
        let Some(rel) = crate::platform::path_strip_prefix(&f.path, root) else { continue };
        let mut c = rel.components();
        let key = match (c.next(), c.next()) {
            (Some(first), Some(_)) => root.join(first.as_os_str()),
            _ => root.clone(),
        };
        let e = all.entry(key).or_insert(0);
        *e = e.saturating_add(f.size);
    }
    let mut folders: Vec<(PathBuf, u64)> = all.into_iter().collect();
    folders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    folders.truncate(MAX_FOLDERS);
    Snapshot {
        taken_at: now,
        files: files.len(),
        bytes: files.iter().fold(0u64, |a, f| a.saturating_add(f.size)),
        wasted,
        large,
        folders,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct ChangeReport {
    /// When the earlier scan was taken; `None` = there was no earlier scan to compare with.
    pub since: Option<i64>,
    pub new_large: Vec<(PathBuf, u64)>,
    pub gone_large: usize,
    pub grown: Vec<FolderGrowth>,
    pub files_delta: i64,
    pub bytes_delta: i64,
    pub wasted_delta: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FolderGrowth {
    pub path: PathBuf,
    pub from: u64,
    pub to: u64,
}

const MIN_GROWTH: u64 = 100 * 1024 * 1024;

fn delta(new: u64, old: u64) -> i64 {
    (i128::from(new) - i128::from(old)).clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

pub fn diff_snapshots(old: Option<&Snapshot>, new: &Snapshot) -> ChangeReport {
    let Some(old) = old else { return ChangeReport::default() };
    let old_large: HashMap<&PathBuf, u64> = old.large.iter().map(|(p, s)| (p, *s)).collect();
    let new_large_set: HashMap<&PathBuf, u64> = new.large.iter().map(|(p, s)| (p, *s)).collect();
    let mut new_large: Vec<(PathBuf, u64)> =
        new.large.iter().filter(|(p, _)| !old_large.contains_key(p)).cloned().collect();
    new_large.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    new_large.truncate(20);
    let gone_large = old.large.iter().filter(|(p, _)| !new_large_set.contains_key(p)).count();
    let old_f: HashMap<&PathBuf, u64> = old.folders.iter().map(|(p, s)| (p, *s)).collect();
    let mut grown: Vec<FolderGrowth> = new
        .folders
        .iter()
        .filter_map(|(p, to)| {
            let from = old_f.get(p).copied().unwrap_or(0);
            // a brand-new folder counts as growth from nothing
            (to.saturating_sub(from) >= MIN_GROWTH).then(|| FolderGrowth { path: p.clone(), from, to: *to })
        })
        .collect();
    grown.sort_by(|a, b| (b.to - b.from).cmp(&(a.to - a.from)).then(a.path.cmp(&b.path)));
    grown.truncate(10);
    ChangeReport {
        since: Some(old.taken_at),
        new_large,
        gone_large,
        grown,
        files_delta: (new.files as i64).saturating_sub(old.files as i64),
        bytes_delta: delta(new.bytes, old.bytes),
        wasted_delta: delta(new.wasted, old.wasted),
    }
}

/// A stable file name for the set of scanned folders: the same folders always map to the same
/// record, a different set to another, so scanning only Downloads never overwrites a scan of Code.
pub fn snapshot_file(dir: &Path, roots: &[PathBuf]) -> PathBuf {
    let mut keys: Vec<String> = roots
        .iter()
        .map(|r| crate::platform::comparable(r).to_string_lossy().to_lowercase())
        .collect();
    keys.sort();
    keys.dedup();
    let h = blake3::hash(keys.join("\n").as_bytes());
    dir.join("snapshots").join(format!("{}.json", &h.to_hex()[..16]))
}

pub fn load_snapshot(file: &Path) -> Option<Snapshot> {
    let md = std::fs::metadata(file).ok()?;
    if md.len() > 64 * 1024 * 1024 {
        return None; // not something we wrote
    }
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

pub fn save_snapshot(file: &Path, snap: &Snapshot) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(snap).map_err(std::io::Error::other)?)?;
    crate::platform::replace_file(&tmp, file)
}

/// Compare a new scan with the saved baseline and update the baseline, in one step.
///
/// `complete` must be false when the scan could not read some folders. Such a scan would make
/// files in the unread folders look "gone" (and, next time, "new"), so it is neither compared nor
/// saved: the last good baseline stays.
pub fn record_scan(file: &Path, new: &Snapshot, complete: bool) -> ChangeReport {
    if !complete {
        return ChangeReport::default();
    }
    let report = diff_snapshots(load_snapshot(file).as_ref(), new);
    let _ = save_snapshot(file, new);
    report
}
