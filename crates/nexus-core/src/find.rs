//! Quick search and recent files over the list from the LAST scan. Nothing here touches the disk:
//! it answers from names, sizes and dates already collected, so it is instant and read-only.

use crate::projects::Project;
use crate::walk::FileEntry;
use serde::Serialize;
use std::path::PathBuf;

pub const MAX_QUERY_CHARS: usize = 200;
pub const MAX_RESULTS: usize = 100;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub size: u64,
    pub mtime: i64,
    pub score: u32,
}

fn tokens(query: &str) -> Vec<String> {
    query
        .chars()
        .take(MAX_QUERY_CHARS)
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .take(8)
        .map(|t| t.to_string())
        .collect()
}

/// Files whose name (or, for words that are not in the name, whose folder path) contains EVERY
/// word typed. Name matches rank above path matches; ties go to the newest file.
pub fn search_files(files: &[FileEntry], query: &str, limit: usize) -> Vec<Hit> {
    let toks = tokens(query);
    if toks.is_empty() {
        return Vec::new();
    }
    let limit = limit.clamp(1, MAX_RESULTS);
    let joined = toks.join(" ");
    let mut hits: Vec<Hit> = Vec::new();
    for f in files {
        let name = f.path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if crate::noise::is_noise(&f.path) {
            continue;
        }
        let mut in_name = 0u32;
        let mut ok = true;
        let mut path_lc: Option<String> = None;
        for t in &toks {
            if name.contains(t.as_str()) {
                in_name += 1;
            } else {
                let p = path_lc.get_or_insert_with(|| f.path.to_string_lossy().to_lowercase());
                if !p.contains(t.as_str()) {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let stem = f.path.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut score = in_name * 10;
        if name == joined || stem == joined {
            score += 100;
        } else if name.starts_with(&toks[0]) {
            score += 40;
        }
        hits.push(Hit { path: f.path.clone(), size: f.size, mtime: f.mtime, score });
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then(b.mtime.cmp(&a.mtime)).then(a.path.cmp(&b.path)));
    hits.truncate(limit);
    hits
}

/// Projects whose folder name contains every word typed (newest first is the caller's job).
pub fn search_projects<'a>(projects: &'a [Project], query: &str, limit: usize) -> Vec<&'a Project> {
    let toks = tokens(query);
    if toks.is_empty() {
        return Vec::new();
    }
    projects
        .iter()
        .filter(|p| {
            let n = p.name.to_lowercase();
            toks.iter().all(|t| n.contains(t.as_str()))
        })
        .take(limit.clamp(1, MAX_RESULTS))
        .collect()
}

/// Files changed in the last `days` days, newest first: what you were working on. Build output,
/// dependency folders, hidden files and system noise are left out. A date a little in the future
/// (clock skew, a download stamped by a server) counts as "now"; a date far in the future is
/// ignored, because it says nothing true about recency.
///
/// "Hidden" and "build output" are judged on the part of the path BELOW the scanned folder, so a
/// folder that happens to live inside `~/.local` or a `build/` directory still works.
pub fn recent_files_in(files: &[FileEntry], roots: &[std::path::PathBuf], now: i64, days: u32, limit: usize) -> Vec<Hit> {
    let from = now.saturating_sub(i64::from(days) * 86_400);
    let until = now.saturating_add(86_400);
    let below_root = |p: &std::path::Path| -> std::path::PathBuf {
        roots
            .iter()
            .filter_map(|r| crate::platform::path_strip_prefix(p, r).map(|rel| (r.components().count(), rel)))
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, rel)| rel)
            .unwrap_or_else(|| p.to_path_buf())
    };
    let mut out: Vec<Hit> = files
        .iter()
        .filter(|f| f.mtime >= from && f.mtime <= until)
        .filter(|f| !crate::noise::is_noise(&f.path))
        .filter(|f| {
            !below_root(&f.path).components().any(|c| {
                c.as_os_str().to_str().is_some_and(|n| {
                    crate::hub::IGNORED_DIRS.contains(&n) || (n.starts_with('.') && n != "." && n != "..")
                })
            })
        })
        .map(|f| Hit { path: f.path.clone(), size: f.size, mtime: f.mtime, score: 0 })
        .collect();
    out.sort_by(|a, b| b.mtime.cmp(&a.mtime).then(a.path.cmp(&b.path)));
    out.truncate(limit.clamp(1, MAX_RESULTS));
    out
}

/// `recent_files_in` without scanned folders: the whole path is judged. Kept for callers that only
/// have a file list.
pub fn recent_files(files: &[FileEntry], now: i64, days: u32, limit: usize) -> Vec<Hit> {
    recent_files_in(files, &[], now, days, limit)
}
