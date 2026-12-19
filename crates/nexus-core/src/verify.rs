//! Verify a copy: compare a folder with its copy (on a USB drive, a server, a backup) and say what
//! is missing from the copy, what differs, and what is only in the copy.
//!
//! Read-only. A file counts as the same only when its FULL content hash matches (BLAKE3), the same
//! rule the duplicate finder uses; names and sizes only narrow what has to be read. Nothing is
//! written, moved or deleted.
//!
//! Honest limits, shown to the user: a file that could not be read is reported as "could not be
//! checked", never as "missing" or "same"; a folder that could not be listed makes the answer
//! "incomplete" instead of "complete".

use crate::control::{Phase, ScanControl};
use crate::walk::{walk_with, FileEntry, ScanOptions};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One way a copy can differ from its original.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Difference {
    /// The path RELATIVE to the compared folder, written with `/` on every system.
    pub path: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct VerifyReport {
    pub original: PathBuf,
    pub copy: PathBuf,
    /// Files in the original that were compared.
    pub files_in_original: usize,
    pub files_in_copy: usize,
    /// Present in both, content identical.
    pub same: usize,
    /// In the original, not in the copy.
    pub missing: Vec<Difference>,
    /// In both, content differs.
    pub different: Vec<Difference>,
    /// Only in the copy (not in the original).
    pub extra: Vec<Difference>,
    /// Files that could not be read on one side, so nothing can be said about them.
    pub unchecked: Vec<Difference>,
    /// Folders that could not be listed on either side: the answer may be incomplete.
    pub unreadable_folders: Vec<String>,
    /// True only when nothing is missing, different, extra or unchecked and every folder was read.
    pub identical: bool,
    /// True when some part of either folder could not be read or checked.
    pub incomplete: bool,
    /// More differences exist than were listed (each list is capped).
    pub truncated: bool,
}

/// Each list is capped so a copy that is completely different cannot produce a huge answer.
pub const MAX_LISTED: usize = 2000;

/// Names that differ between systems without the content differing, or that the operating system
/// invents (`.DS_Store`, `Thumbs.db`). They are left out of both sides so a copy made on another
/// system is not reported as "missing" something nobody wrote.
fn is_system_litter(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel).to_lowercase();
    matches!(name.as_str(), ".ds_store" | "thumbs.db" | "desktop.ini" | ".localized") || name.starts_with("._")
}

/// `a/b/c` for any platform's separators, so both sides compare by the same text.
fn relative(root: &Path, p: &Path) -> Option<String> {
    let r = crate::platform::path_strip_prefix(p, root)?;
    let parts: Vec<String> = r.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// Compare names the way the system the copy lives on would: a copy on a case-insensitive drive may
/// have `Report.TXT` where the original has `report.txt`. Those are the same file, so they pair
/// up; when BOTH sides hold names that differ only in case, they are treated as separate files.
fn key(rel: &str, fold_case: bool) -> String {
    if fold_case {
        rel.to_lowercase()
    } else {
        rel.to_string()
    }
}

fn hash_file(path: &Path, ctl: &ScanControl) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if ctl.is_cancelled() {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        ctl.add_bytes(n as u64);
    }
    Ok(h.finalize().to_hex().to_string())
}

/// What one side holds: its files by relative path, the folders that could not be read, and whether
/// two of its names differ only in letter case.
type Side = (BTreeMap<String, FileEntry>, Vec<String>, bool);

fn entries(root: &Path, ctl: &Arc<ScanControl>) -> Result<Side, crate::control::Cancelled> {
    // Every file is compared, including ones inside folders a normal scan skips (node_modules,
    // hidden folders): a backup that silently leaves those out is exactly what this must reveal.
    let opts = ScanOptions { excludes: Vec::new() };
    let w = walk_with(&[root.to_path_buf()], &opts, ctl)?;
    let unreadable: Vec<String> = w.skipped.iter().map(|s| s.path.to_string_lossy().into_owned()).collect();
    let mut m = BTreeMap::new();
    let mut had_case_clash = false;
    let mut seen_lower: HashMap<String, String> = HashMap::new();
    for f in w.files {
        let Some(rel) = relative(root, &f.path) else { continue };
        if is_system_litter(&rel) {
            continue;
        }
        let low = rel.to_lowercase();
        if let Some(prev) = seen_lower.get(&low) {
            if prev != &rel {
                had_case_clash = true;
            }
        }
        seen_lower.insert(low, rel.clone());
        m.insert(rel, f);
    }
    Ok((m, unreadable, had_case_clash))
}

/// Compare `original` with `copy`. Cancel through `ctl`.
pub fn verify_copy(original: &Path, copy: &Path, ctl: &Arc<ScanControl>) -> Result<VerifyReport, String> {
    let o = crate::platform::canonicalize(original).map_err(|_| format!("Not a readable folder: {}", original.display()))?;
    let c = crate::platform::canonicalize(copy).map_err(|_| format!("Not a readable folder: {}", copy.display()))?;
    if !o.is_dir() {
        return Err(format!("Not a folder: {}", original.display()));
    }
    if !c.is_dir() {
        return Err(format!("Not a folder: {}", copy.display()));
    }
    if crate::platform::comparable(&o) == crate::platform::comparable(&c) {
        return Err("These are the same folder. Choose the original and its copy.".into());
    }
    // One inside the other would compare a folder with part of itself and call it "extra".
    if crate::platform::path_starts_with(&c, &o) || crate::platform::path_starts_with(&o, &c) {
        return Err("One folder is inside the other. Choose two separate folders.".into());
    }

    let cancelled = |_| "cancelled".to_string();
    let (orig, mut unreadable, clash_o) = entries(&o, ctl).map_err(cancelled)?;
    let (cp, unreadable_c, clash_c) = entries(&c, ctl).map_err(cancelled)?;
    unreadable.extend(unreadable_c);

    // Fold case only when neither side can tell two names apart by case.
    let fold = !(clash_o || clash_c);
    let mut copy_by_key: HashMap<String, (&String, &FileEntry)> = HashMap::new();
    for (rel, e) in &cp {
        copy_by_key.insert(key(rel, fold), (rel, e));
    }
    let orig_keys: std::collections::HashSet<String> = orig.keys().map(|r| key(r, fold)).collect();

    ctl.set_phase(Phase::HashingFull);
    let mut rep = VerifyReport {
        original: o.clone(),
        copy: c.clone(),
        files_in_original: orig.len(),
        files_in_copy: cp.len(),
        same: 0,
        missing: Vec::new(),
        different: Vec::new(),
        extra: Vec::new(),
        unchecked: Vec::new(),
        unreadable_folders: unreadable,
        identical: false,
        incomplete: false,
        truncated: false,
    };
    let push = |list: &mut Vec<Difference>, trunc: &mut bool, d: Difference| {
        if list.len() < MAX_LISTED {
            list.push(d)
        } else {
            *trunc = true
        }
    };

    for (rel, oe) in &orig {
        ctl.check().map_err(|_| "cancelled".to_string())?;
        let Some((_, ce)) = copy_by_key.get(&key(rel, fold)) else {
            push(&mut rep.missing, &mut rep.truncated, Difference { path: rel.clone(), detail: format!("{} bytes, not in the copy", oe.size) });
            continue;
        };
        // Different size: certainly different, nothing needs reading.
        if oe.size != ce.size {
            push(
                &mut rep.different,
                &mut rep.truncated,
                Difference { path: rel.clone(), detail: format!("original {} bytes, copy {} bytes", oe.size, ce.size) },
            );
            continue;
        }
        let (ha, hb) = (hash_file(&oe.path, ctl), hash_file(&ce.path, ctl));
        match (ha, hb) {
            (Ok(a), Ok(b)) if a == b => rep.same += 1,
            (Ok(_), Ok(_)) => push(&mut rep.different, &mut rep.truncated, Difference { path: rel.clone(), detail: "same size, different content".into() }),
            (Err(e), _) | (_, Err(e)) if e.kind() == std::io::ErrorKind::Interrupted => return Err("cancelled".into()),
            (Err(e), _) => {
                push(&mut rep.unchecked, &mut rep.truncated, Difference { path: rel.clone(), detail: format!("the original could not be read: {e}") })
            }
            (_, Err(e)) => push(&mut rep.unchecked, &mut rep.truncated, Difference { path: rel.clone(), detail: format!("the copy could not be read: {e}") }),
        }
    }
    for rel in cp.keys() {
        if !orig_keys.contains(&key(rel, fold)) {
            let size = cp[rel].size;
            push(&mut rep.extra, &mut rep.truncated, Difference { path: rel.clone(), detail: format!("{size} bytes, only in the copy") });
        }
    }
    rep.incomplete = !rep.unreadable_folders.is_empty() || !rep.unchecked.is_empty();
    rep.identical = !rep.incomplete && rep.missing.is_empty() && rep.different.is_empty() && rep.extra.is_empty();
    Ok(rep)
}

/// One plain sentence that is always true: never "backed up", only what was compared.
pub fn headline(r: &VerifyReport) -> String {
    if r.identical {
        return format!("The copy matches: all {} files are identical, nothing is missing and nothing extra.", r.same);
    }
    let mut parts = Vec::new();
    if !r.missing.is_empty() {
        parts.push(format!("{}{} missing from the copy", r.missing.len(), if r.truncated { "+" } else { "" }));
    }
    if !r.different.is_empty() {
        parts.push(format!("{} different", r.different.len()));
    }
    if !r.extra.is_empty() {
        parts.push(format!("{} only in the copy", r.extra.len()));
    }
    if !r.unchecked.is_empty() {
        parts.push(format!("{} could not be checked", r.unchecked.len()));
    }
    let mut s = if parts.is_empty() { "No differences were found".to_string() } else { format!("The copy does not match: {}", parts.join(", ")) };
    s.push('.');
    if !r.unreadable_folders.is_empty() {
        s.push_str(&format!(" {} folder(s) could not be read, so this answer may be incomplete.", r.unreadable_folders.len()));
    }
    s
}
