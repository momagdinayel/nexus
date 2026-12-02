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
        let (Some(parent), Some(stem), ext) = (
            f.path.parent(),
            f.path.file_stem().and_then(|s| s.to_str()),
            f.path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        ) else {
            continue;
        };
        let key = base_key(stem, &marker);
        if key.is_empty() {
            continue;
        }
        groups
            .entry((parent.to_path_buf(), key, ext.to_lowercase()))
            .or_default()
            .push(f.path.clone());
    }

    let mut out: Vec<SimilarGroup> = groups
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|((_, base, _), mut paths)| {
            paths.sort();
            SimilarGroup {
                kind: SimilarKind::VersionedName,
                base,
                paths,
            }
        })
        .collect();

    // Archive beside a folder of the same name: stem(zip) == dir name.
    let dirs: std::collections::HashSet<PathBuf> = files
        .iter()
        .filter_map(|f| f.path.parent().map(|p| p.to_path_buf()))
        .collect();
    for f in files {
        let ext = f.path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        if matches!(ext.as_str(), "zip" | "tar" | "gz" | "tgz" | "7z" | "rar") {
            let sibling = f.path.with_extension("");
            if dirs.contains(&sibling) {
                out.push(SimilarGroup {
                    kind: SimilarKind::ArchiveBesideFolder,
                    base: sibling
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    paths: vec![f.path.clone(), sibling],
                });
            }
        }
    }
    out.sort_by(|a, b| a.base.cmp(&b.base));
    out
}
