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

// ---------------------------------------------------------------- the disk map

/// One box of the disk map: a folder or a file directly inside the folder being looked at.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MapEntry {
    pub name: String,
    pub path: PathBuf,
    /// Everything inside it (or the file's own size).
    pub bytes: u64,
    /// Files inside it (1 for a file).
    pub files: usize,
    pub is_folder: bool,
}

/// What is directly inside `folder`, biggest first, with sizes that include everything below, from
/// the last scan's file list only: no disk is read, and a folder that was not scanned cannot be
/// asked about. `folder` itself is part of the answer's header.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DiskMap {
    pub folder: PathBuf,
    pub total_bytes: u64,
    pub total_files: usize,
    pub entries: Vec<MapEntry>,
    /// Entries beyond the most that are returned, folded into one "other" total.
    pub other_bytes: u64,
    pub other_count: usize,
}

/// Most boxes returned for one folder; the rest are summed into `other_*`.
pub const MAX_MAP_ENTRIES: usize = 60;

/// The map for `folder`, or `None` when `folder` is not one of the scanned folders or inside one.
pub fn disk_map(files: &[FileEntry], roots: &[PathBuf], folder: &Path) -> Option<DiskMap> {
    let folder = crate::platform::comparable(folder);
    let inside_a_root = roots.iter().any(|r| crate::platform::path_starts_with(&folder, r));
    if !inside_a_root {
        return None;
    }
    let mut kids: HashMap<std::ffi::OsString, MapEntry> = HashMap::new();
    let (mut total_bytes, mut total_files) = (0u64, 0usize);
    for f in files {
        let Some(rel) = crate::platform::path_strip_prefix(&f.path, &folder) else { continue };
        let mut comps = rel.components();
        let Some(first) = comps.next() else { continue };
        let is_folder = comps.next().is_some();
        let key = first.as_os_str().to_os_string();
        let e = kids.entry(key).or_insert_with(|| MapEntry {
            name: first.as_os_str().to_string_lossy().into_owned(),
            path: folder.join(first.as_os_str()),
            bytes: 0,
            files: 0,
            is_folder,
        });
        e.bytes = e.bytes.saturating_add(f.size);
        e.files += 1;
        total_bytes = total_bytes.saturating_add(f.size);
        total_files += 1;
    }
    let mut entries: Vec<MapEntry> = kids.into_values().collect();
    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let (mut other_bytes, mut other_count) = (0u64, 0usize);
    if entries.len() > MAX_MAP_ENTRIES {
        for e in &entries[MAX_MAP_ENTRIES..] {
            other_bytes = other_bytes.saturating_add(e.bytes);
            other_count += 1;
        }
        entries.truncate(MAX_MAP_ENTRIES);
    }
    Some(DiskMap { folder, total_bytes, total_files, entries, other_bytes, other_count })
}

/// A rectangle of the treemap, in whatever unit the caller picks (the interface uses percent).
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Squarified treemap layout (Bruls, Huizing, van Wijk): one rectangle per size, area proportional
/// to the size, filling `bounds` exactly, with boxes kept as close to square as possible so labels
/// stay readable. Sizes must be given biggest first. A size of 0 gets a zero-area rectangle at the
/// edge, never a negative or NaN one. Pure geometry, tested exactly.
pub fn treemap_layout(sizes: &[u64], bounds: Rect) -> Vec<Rect> {
    let mut out = vec![Rect { x: bounds.x, y: bounds.y, w: 0.0, h: 0.0 }; sizes.len()];
    let total: f64 = sizes.iter().map(|&s| s as f64).sum();
    if sizes.is_empty() || total <= 0.0 || bounds.w <= 0.0 || bounds.h <= 0.0 || !bounds.w.is_finite() || !bounds.h.is_finite() {
        return out;
    }
    let scale = bounds.w * bounds.h / total;
    let areas: Vec<f64> = sizes.iter().map(|&s| s as f64 * scale).collect();
    let mut rest = bounds;
    let mut i = 0;
    while i < areas.len() {
        let short = rest.w.min(rest.h);
        // grow the row while the worst aspect ratio improves
        let mut j = i + 1;
        let worst = |row: &[f64]| -> f64 {
            let s: f64 = row.iter().sum();
            let (mx, mn) = (row.iter().cloned().fold(0.0, f64::max), row.iter().cloned().fold(f64::INFINITY, f64::min));
            (short * short * mx / (s * s)).max(s * s / (short * short * mn))
        };
        while j < areas.len() && areas[j] > 0.0 && worst(&areas[i..=j]) <= worst(&areas[i..j]) {
            j += 1;
        }
        let row = &areas[i..j];
        let s: f64 = row.iter().sum();
        // The space left can shrink to nothing when the first boxes are enormous next to the rest (a
        // billion to one). Dividing by it would give infinite boxes; what is left is too small to
        // draw, so those boxes keep their zero rectangles.
        if rest.w <= 0.0 || rest.h <= 0.0 || !s.is_finite() || s <= 0.0 {
            break; // also reached when every remaining size is zero: they keep their zero rectangles
        }
        if rest.w >= rest.h {
            // a column on the left, as tall as the remaining space
            let cw = s / rest.h;
            let mut y = rest.y;
            for (k, a) in row.iter().enumerate() {
                let h = a / cw;
                out[i + k] = Rect { x: rest.x, y, w: cw, h };
                y += h;
            }
            rest = Rect { x: rest.x + cw, y: rest.y, w: (rest.w - cw).max(0.0), h: rest.h };
        } else {
            let rh = s / rest.w;
            let mut x = rest.x;
            for (k, a) in row.iter().enumerate() {
                let w = a / rh;
                out[i + k] = Rect { x, y: rest.y, w, h: rh };
                x += w;
            }
            rest = Rect { x: rest.x, y: rest.y + rh, w: rest.w, h: (rest.h - rh).max(0.0) };
        }
        i = j;
    }
    out
}
