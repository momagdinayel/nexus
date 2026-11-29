use crate::cache::HashCache;
use crate::walk::FileEntry;
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

const PARTIAL_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct DupeGroup {
    pub hash: String,
    pub size: u64,
    pub paths: Vec<PathBuf>,
    /// Bytes recoverable if all but one copy were removed (informational only).
    pub wasted_bytes: u64,
    /// Every copy is a system/cache/temp file (`.DS_Store`, `.lastUpdated`, ...).
    pub noise: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct DupeReport {
    pub groups: Vec<DupeGroup>,
    pub files_considered: usize,
    pub partial_hashed: usize,
    pub full_hashed: usize,
    pub unreadable: Vec<PathBuf>,
}

fn partial_hash(path: &PathBuf) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; PARTIAL_BYTES];
    let n = f.read(&mut buf)?;
    Ok(blake3::hash(&buf[..n]).to_hex().to_string())
}

fn full_hash(path: &PathBuf) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_hex().to_string())
}

/// Find files with identical content. A pair is only reported when the full
/// BLAKE3 hashes match; size and partial hash only narrow the candidates.
pub fn find_duplicates(files: &[FileEntry], cache: &mut HashCache, min_size: u64) -> DupeReport {
    let mut report = DupeReport::default();

    // Stage 1: group by size. Zero-byte files are not meaningful duplicates.
    let mut by_size: HashMap<u64, Vec<&FileEntry>> = HashMap::new();
    for f in files.iter().filter(|f| f.size >= min_size.max(1)) {
        by_size.entry(f.size).or_default().push(f);
    }
    let candidates: Vec<&FileEntry> = by_size
        .into_values()
        .filter(|v| v.len() > 1)
        .flatten()
        .collect();
    report.files_considered = candidates.len();

    // Stage 2: partial hash (cache hit when size+mtime unchanged).
    // Cache lookups are cheap and sequential (the SQLite connection is not Sync);
    // only the actual file reads run in parallel.
    let cached_partial: Vec<(&FileEntry, Option<String>)> = candidates
        .iter()
        .map(|e| (*e, cache.lookup(e).and_then(|r| r.partial.clone())))
        .collect();
    let results: Vec<(&FileEntry, Option<String>, bool)> = cached_partial
        .into_par_iter()
        .map(|(e, hit)| match hit {
            Some(h) => (e, Some(h), false),
            None => (e, partial_hash(&e.path).ok(), true),
        })
        .collect();

    let mut by_partial: HashMap<(u64, String), Vec<&FileEntry>> = HashMap::new();
    for (e, h, fresh) in results {
        match h {
            Some(h) => {
                if fresh {
                    report.partial_hashed += 1;
                    cache.record(e, false, h.clone());
                }
                by_partial.entry((e.size, h)).or_default().push(e);
            }
            None => report.unreadable.push(e.path.clone()),
        }
    }
    let survivors: Vec<&FileEntry> = by_partial
        .into_values()
        .filter(|v| v.len() > 1)
        .flatten()
        .collect();

    // Stage 3: full hash on the survivors only.
    let cached_full: Vec<(&FileEntry, Option<String>)> = survivors
        .iter()
        .map(|e| (*e, cache.lookup(e).and_then(|r| r.full.clone())))
        .collect();
    let full: Vec<(&FileEntry, Option<String>, bool)> = cached_full
        .into_par_iter()
        .map(|(e, hit)| match hit {
            Some(h) => (e, Some(h), false),
            None => (e, full_hash(&e.path).ok(), true),
        })
        .collect();

    let mut by_full: HashMap<(u64, String), Vec<PathBuf>> = HashMap::new();
    for (e, h, fresh) in full {
        match h {
            Some(h) => {
                if fresh {
                    report.full_hashed += 1;
                    cache.record(e, true, h.clone());
                }
                by_full.entry((e.size, h)).or_default().push(e.path.clone());
            }
            None => report.unreadable.push(e.path.clone()),
        }
    }

    for ((size, hash), mut paths) in by_full {
        if paths.len() > 1 {
            paths.sort();
            let wasted_bytes = size * (paths.len() as u64 - 1);
            let noise = paths.iter().all(|p| crate::noise::is_noise(p));
            report.groups.push(DupeGroup {
                hash,
                size,
                paths,
                wasted_bytes,
                noise,
            });
        }
    }
    report
        .groups
        .sort_by(|a, b| b.wasted_bytes.cmp(&a.wasted_bytes).then(a.hash.cmp(&b.hash)));
    report
}
