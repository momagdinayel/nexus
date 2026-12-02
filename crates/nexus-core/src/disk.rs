//! Free disk space and "where did it go". Reading free space asks the operating system; the
//! biggest-folders view works from the last scan's list and reads no disk.

use crate::walk::FileEntry;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DiskLevel {
    Ok,
    Low,
    Critical,
    Unknown,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DiskStatus {
    pub total: u64,
    pub free: u64,
    pub level: DiskLevel,
}

const GIB: u64 = 1024 * 1024 * 1024;

/// Low: under 10% free or under 10 GiB. Critical: under 5% free or under 2 GiB. Pure, so the
/// thresholds are tested exactly.
pub fn disk_level(total: u64, free: u64) -> DiskLevel {
    if total == 0 {
        return DiskLevel::Unknown;
    }
    let free = free.min(total);
    let pct_x1000 = (u128::from(free) * 1000 / u128::from(total)) as u64; // tenths of a percent
    if pct_x1000 < 50 || free < 2 * GIB {
        DiskLevel::Critical
    } else if pct_x1000 < 100 || free < 10 * GIB {
        DiskLevel::Low
    } else {
        DiskLevel::Ok
    }
}

/// Free space on the disk that holds `path` (space a normal user can use). Never an error: an
/// unreadable disk is reported as Unknown instead of a false "all fine".
pub fn disk_status(path: &Path) -> DiskStatus {
    // Windows answers for the DRIVE even when the folder does not exist, which would report a
    // disk for a path that is not there. A path that cannot be read is "unknown", on every system.
    if std::fs::metadata(path).is_err() {
        return DiskStatus { total: 0, free: 0, level: DiskLevel::Unknown };
    }
    match (fs4::total_space(path), fs4::available_space(path)) {
        (Ok(total), Ok(free)) => DiskStatus { total, free, level: disk_level(total, free) },
        _ => DiskStatus { total: 0, free: 0, level: DiskLevel::Unknown },
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FolderSize {
    pub path: PathBuf,
    pub bytes: u64,
    pub files: usize,
}

/// The largest first-level folders under each scanned folder, from the scan's file list. Files
/// sitting directly in a scanned folder are grouped under that folder's own path.
pub fn biggest_folders(files: &[FileEntry], roots: &[PathBuf], n: usize) -> Vec<FolderSize> {
    let mut sums: HashMap<PathBuf, (u64, usize)> = HashMap::new();
    for f in files {
        // The deepest root that contains the file, so nested chosen roots are not double counted.
        let root = roots
            .iter()
            .filter(|r| crate::platform::path_starts_with(&f.path, r))
            .max_by_key(|r| r.components().count());
        let Some(root) = root else { continue };
        let Some(rel) = crate::platform::path_strip_prefix(&f.path, root) else { continue };
        let mut comps = rel.components();
        let first = comps.next();
        let key = match (first, comps.next()) {
            (Some(c), Some(_)) => root.join(c.as_os_str()), // inside a sub-folder
            _ => root.clone(),                              // directly in the root
        };
        let e = sums.entry(key).or_insert((0, 0));
        e.0 = e.0.saturating_add(f.size);
        e.1 += 1;
    }
    let mut v: Vec<FolderSize> = sums.into_iter().map(|(path, (bytes, files))| FolderSize { path, bytes, files }).collect();
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
    v.truncate(n.clamp(1, 50));
    v
}

/// The menu-bar / tray text for the disk: (menu line, tooltip). Never blank, so the menu never
/// shows an empty row; an unreadable disk says so instead of looking fine.
pub fn disk_menu_text(d: &DiskStatus) -> (String, String) {
    let gb = |b: u64| format!("{:.1} GB", b as f64 / (1024.0 * 1024.0 * 1024.0));
    match d.level {
        DiskLevel::Critical => (format!("Disk almost full: {} free", gb(d.free)), format!("NEXUS: disk almost full ({} free)", gb(d.free))),
        DiskLevel::Low => (format!("Disk getting full: {} free", gb(d.free)), format!("NEXUS: disk getting full ({} free)", gb(d.free))),
        DiskLevel::Ok => (format!("Disk: {} free", gb(d.free)), format!("NEXUS: disk {} free", gb(d.free))),
        DiskLevel::Unknown => ("Disk: free space unknown".to_string(), "NEXUS: disk space unknown".to_string()),
    }
}
