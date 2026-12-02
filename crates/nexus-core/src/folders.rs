use crate::dupes::DupeReport;
use crate::noise::is_noise;
use crate::walk::FileEntry;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Two folders whose files are largely byte-identical.
/// `matched_files` counts content-identical files present in both folders
/// (any filename, any subfolder); `similarity` = matched / the larger folder's file count.
#[derive(Debug, Clone, Serialize)]
pub struct FolderPair {
    pub a: PathBuf,
    pub b: PathBuf,
    pub matched_files: usize,
    pub files_a: usize,
    pub files_b: usize,
    pub similarity: f64,
    /// Bytes in `a` whose content also exists in `b`.
    pub shared_bytes: u64,
}

/// Parent directories of `p`, from its own folder up to (and including) the
/// scan root that contains it. Empty if `p` is under none of the roots.
fn ancestors_within<'a>(p: &'a Path, roots: &'a [PathBuf]) -> Vec<&'a Path> {
    let Some(root) = roots.iter().find(|r| crate::platform::path_starts_with(p, r)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for a in p.ancestors().skip(1) {
        out.push(a);
        if a == root.as_path() {
            break;
        }
    }
    out
}

/// Find folder pairs that are mostly duplicates of each other, built on the
/// full-hash duplicate groups already computed (no extra hashing).
/// Noise files (`.DS_Store`, ...) are ignored. Pairs where one folder contains
/// the other are skipped, and pairs covered by a larger qualifying pair are pruned.
pub fn find_duplicate_folders(
    files: &[FileEntry],
    report: &DupeReport,
    roots: &[PathBuf],
    min_similarity: f64,
    min_files: usize,
) -> Vec<FolderPair> {
    // File counts per directory (recursive), noise excluded.
    let mut count: HashMap<&Path, usize> = HashMap::new();
    for f in files.iter().filter(|f| !is_noise(&f.path)) {
        for a in ancestors_within(&f.path, roots) {
            *count.entry(a).or_default() += 1;
        }
    }

    // Directories that contain a copy of each (non-noise) duplicate group.
    let group_dirs: Vec<(Vec<&Path>, u64)> = report
        .groups
        .iter()
        .filter(|g| !g.noise)
        .map(|g| {
            let mut dirs: HashSet<&Path> = HashSet::new();
            for p in &g.paths {
                dirs.extend(ancestors_within(p, roots));
            }
            (dirs.into_iter().collect(), g.size)
        })
        .collect();

    // Pruning: a folder can only be part of a qualifying pair if the number of
    // groups it holds is at least `min_files` and at least `min_similarity` of its
    // own file count (matched <= groups_in_dir, and similarity divides by the larger
    // folder). This keeps the pair phase from going quadratic on groups with many copies.
    let mut groups_in_dir: HashMap<&Path, usize> = HashMap::new();
    for (dirs, _) in &group_dirs {
        for &d in dirs {
            *groups_in_dir.entry(d).or_default() += 1;
        }
    }
    let viable = |d: &Path| -> bool {
        let g = groups_in_dir.get(d).copied().unwrap_or(0);
        let f = count.get(d).copied().unwrap_or(usize::MAX);
        g >= min_files && (g as f64) >= min_similarity * f as f64
    };

    let mut pairs: HashMap<(&Path, &Path), (usize, u64)> = HashMap::new();
    for (dirs, size) in &group_dirs {
        let dirs: Vec<&Path> = dirs.iter().copied().filter(|d| viable(d)).collect();
        for (i, &a) in dirs.iter().enumerate() {
            for &b in &dirs[i + 1..] {
                if a.starts_with(b) || b.starts_with(a) {
                    continue;
                }
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                let e = pairs.entry((lo, hi)).or_default();
                e.0 += 1;
                e.1 += size;
            }
        }
    }

    let out: Vec<FolderPair> = pairs
        .into_iter()
        .filter_map(|((a, b), (matched, bytes))| {
            let (fa, fb) = (*count.get(a)?, *count.get(b)?);
            let sim = matched as f64 / fa.max(fb) as f64;
            (matched >= min_files && sim >= min_similarity).then(|| FolderPair {
                a: a.to_path_buf(),
                b: b.to_path_buf(),
                matched_files: matched,
                files_a: fa,
                files_b: fb,
                similarity: sim,
                shared_bytes: bytes,
            })
        })
        .collect();

    let mut out = prune_covered(out);

    out.sort_by(|x, y| {
        y.shared_bytes
            .cmp(&x.shared_bytes)
            .then(x.a.cmp(&y.a))
            .then(x.b.cmp(&y.b))
    });
    out
}

/// Drop every pair that is covered by a qualifying pair of ENCLOSING folders (A/x vs B/x is not
/// news when A vs B is already reported).
///
/// Each pair looks at its own parent folders and asks a hash set "is that pair reported?", about
/// depth x depth lookups, instead of comparing against every other pair. With hundreds of projects
/// repeating the same content the all-against-all comparison took seconds; this takes milliseconds.
fn prune_covered(out: Vec<FolderPair>) -> Vec<FolderPair> {
    let key = |a: &Path, b: &Path| if a < b { (a.to_path_buf(), b.to_path_buf()) } else { (b.to_path_buf(), a.to_path_buf()) };
    let have: HashSet<(PathBuf, PathBuf)> = out.iter().map(|p| key(&p.a, &p.b)).collect();
    out.into_iter()
        .filter(|p| {
            !p.a.ancestors().any(|x| {
                p.b.ancestors().any(|y| {
                    // the pair itself (a, b) does not cover itself
                    !(x == p.a.as_path() && y == p.b.as_path()) && have.contains(&key(x, y))
                })
            })
        })
        .collect()
}

#[doc(hidden)]
pub mod __testing {
    use super::*;
    pub fn prune_fast(v: Vec<FolderPair>) -> Vec<FolderPair> {
        prune_covered(v)
    }
    /// The simple all-against-all version the fast one replaced; kept to prove they agree.
    pub fn prune_naive(mut out: Vec<FolderPair>) -> Vec<FolderPair> {
        let keys: Vec<(PathBuf, PathBuf)> = out.iter().map(|p| (p.a.clone(), p.b.clone())).collect();
        out.retain(|p| {
            !keys.iter().any(|(ka, kb)| {
                (*ka != p.a || *kb != p.b)
                    && ((p.a.starts_with(ka) && p.b.starts_with(kb)) || (p.a.starts_with(kb) && p.b.starts_with(ka)))
            })
        });
        out
    }
}
