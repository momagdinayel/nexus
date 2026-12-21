use crate::walk::FileEntry;
use regex::Regex;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub enum SimilarKind {
    /// Same base name with version/copy markers (`_v2`, `(1)`, `final`, `copy`, `backup`).
    VersionedName,
    /// An archive (`x.zip`) sitting next to a folder `x` that looks extracted from it.
    ArchiveBesideFolder,
    /// Names that differ only by a typo, spacing, punctuation or capital letters (never by numbers).
    NearName,
}

/// Candidates only. NEXUS never claims which file is authoritative or newest.
#[derive(Debug, Clone, Serialize)]
pub struct SimilarGroup {
    pub kind: SimilarKind,
    pub base: String,
    pub paths: Vec<PathBuf>,
}

fn base_key(stem: &str, re: &Regex) -> String {
    let mut s = stem.to_lowercase();
    loop {
        let next = re.replace(&s, "").trim_end_matches(['_', '-', ' ', '.']).to_string();
        if next == s || next.is_empty() {
            break;
        }
        s = next;
    }
    s
}

pub fn find_similar(files: &[FileEntry]) -> Vec<SimilarGroup> {
    let marker = Regex::new(
        r"(?i)(?:[ _\-.]*[(\[]\s*(?:\d+|v\d+(?:\.\d+)*|final|copy|backup|bak|old|new|draft|rev\d*)(?:[ _\-.]*\d+)?\s*[)\]]|[ _\-.]+(?:v\d+(?:\.\d+)*|final|copy|backup|bak|old|new|draft|rev\d*)(?:[ _\-.]*\d+)?)$",
    )
    .unwrap();

    let mut groups: HashMap<(PathBuf, String, String), Vec<PathBuf>> = HashMap::new();
    for f in files {
        let (Some(parent), Some(stem), ext) =
            (f.path.parent(), f.path.file_stem().and_then(|s| s.to_str()), f.path.extension().and_then(|e| e.to_str()).unwrap_or(""))
        else {
            continue;
        };
        let key = base_key(stem, &marker);
        if key.is_empty() {
            continue;
        }
        groups.entry((parent.to_path_buf(), key, ext.to_lowercase())).or_default().push(f.path.clone());
    }

    let mut out: Vec<SimilarGroup> = groups
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|((_, base, _), mut paths)| {
            paths.sort();
            SimilarGroup { kind: SimilarKind::VersionedName, base, paths }
        })
        .collect();

    // Archive beside a folder of the same name: stem(zip) == dir name.
    let dirs: std::collections::HashSet<PathBuf> = files.iter().filter_map(|f| f.path.parent().map(|p| p.to_path_buf())).collect();
    for f in files {
        let ext = f.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if matches!(ext.as_str(), "zip" | "tar" | "gz" | "tgz" | "7z" | "rar") {
            let sibling = f.path.with_extension("");
            if dirs.contains(&sibling) {
                out.push(SimilarGroup {
                    kind: SimilarKind::ArchiveBesideFolder,
                    base: sibling.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    paths: vec![f.path.clone(), sibling],
                });
            }
        }
    }
    out.sort_by(|a, b| a.base.cmp(&b.base));
    out
}

/// Most files of one folder and type that are compared pair by pair; a bigger crowd is skipped, because
/// the work grows with the square of the count and a folder that large is almost always a numbered series.
pub const MAX_NEAR_FILES: usize = 400;

fn letters_only(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Edit distance, giving up (None) once it must exceed `max`.
fn within_distance(a: &[char], b: &[char], max: usize) -> bool {
    if a.len().abs_diff(b.len()) > max {
        return false;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        let mut row_min = cur[0];
        for (j, cb) in b.iter().enumerate() {
            let v = (prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
            row_min = row_min.min(v);
            cur.push(v);
        }
        if row_min > max {
            return false;
        }
        prev = cur;
    }
    prev[b.len()] <= max
}

/// Files in the same folder with the same type whose names are nearly the same without being copies of
/// each other by the usual markers: a typo (`reprot`), other spacing or punctuation, other capitals.
/// Names that differ only in their NUMBERS are a series (photo 1, photo 2) and are never listed, and a
/// file already in a `versioned` group is left out. Candidates only: NEXUS does not say which is right.
pub fn find_near_names(files: &[FileEntry], versioned: &[SimilarGroup]) -> Vec<SimilarGroup> {
    let taken: std::collections::HashSet<&PathBuf> = versioned.iter().flat_map(|g| g.paths.iter()).collect();
    let mut by_place: HashMap<(PathBuf, String), Vec<(&PathBuf, String)>> = HashMap::new();
    for f in files {
        if taken.contains(&f.path) {
            continue;
        }
        let (Some(parent), Some(stem)) = (f.path.parent(), f.path.file_stem().and_then(|s| s.to_str())) else { continue };
        let ext = f.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let key = letters_only(stem);
        if key.chars().count() < 8 {
            continue;
        }
        by_place.entry((parent.to_path_buf(), ext)).or_default().push((&f.path, key));
    }
    let mut out = Vec::new();
    for (_, items) in by_place {
        if items.len() < 2 || items.len() > MAX_NEAR_FILES {
            continue;
        }
        let chars: Vec<Vec<char>> = items.iter().map(|(_, k)| k.chars().collect()).collect();
        let no_digits: Vec<String> = items.iter().map(|(_, k)| k.chars().filter(|c| !c.is_numeric()).collect()).collect();
        let mut parent: Vec<usize> = (0..items.len()).collect();
        fn root(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                let (a, b) = (&items[i].1, &items[j].1);
                let near = if a == b {
                    true
                } else if no_digits[i] == no_digits[j] {
                    false // they differ only by numbers: a series
                } else {
                    let max = if chars[i].len().min(chars[j].len()) < 12 { 1 } else { 2 };
                    within_distance(&chars[i], &chars[j], max)
                };
                if near {
                    let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                    parent[ri] = rj;
                }
            }
        }
        let mut groups: HashMap<usize, Vec<PathBuf>> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            let r = root(&mut parent, i);
            groups.entry(r).or_default().push(item.0.clone());
        }
        for (_, mut paths) in groups {
            if paths.len() > 1 {
                paths.sort();
                let base = paths[0].file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                out.push(SimilarGroup { kind: SimilarKind::NearName, base, paths });
            }
        }
    }
    out.sort_by(|a, b| a.base.cmp(&b.base).then(a.paths.cmp(&b.paths)));
    out
}
