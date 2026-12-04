//! Tidy-up list: empty folders, zero-byte files and broken links.
//!
//! Read-only. This only lists; the one thing that can move anything is the normal archive flow.
//!
//! What counts as "empty" is decided conservatively, because a wrong "this is empty" would be the
//! worst mistake this list could make:
//!
//! * A folder is **empty** only when it holds nothing at all that a person would call content: no
//!   files, no links, and no folders that are not themselves empty. A folder that holds only empty
//!   folders is listed as ONE entry (the outermost), not one per level.
//! * Operating-system litter (`.DS_Store`, `Thumbs.db`, `desktop.ini`) does not make a folder
//!   "not empty", but it is named in the entry so nothing is hidden.
//! * A folder that could not be read is never called empty; it is reported as unreadable.
//! * A **zero-byte file** is listed unless its name says it exists on purpose to be empty
//!   (`.gitkeep`, `.keep`, `__init__.py`, `.gitignore` with nothing in it is still listed: it is a
//!   file the user made).
//! * A **broken link** is a symbolic link whose target does not exist. The link is only described,
//!   never followed and never "fixed".
//! * Folders that mark a project (a `.git` folder, a `node_modules` folder, build output) are never
//!   walked into, and a folder that holds a `.git` entry is never listed as empty.

use crate::control::ScanControl;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TidyKind {
    EmptyFolder,
    ZeroByteFile,
    BrokenLink,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TidyItem {
    pub path: PathBuf,
    pub kind: TidyKind,
    /// A short plain-words explanation (what was found, and any litter inside an "empty" folder).
    pub note: String,
    /// Modified time (Unix seconds), when it could be read.
    pub modified: Option<i64>,
    /// For a broken link: where it points (text only).
    pub target: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct TidyReport {
    pub items: Vec<TidyItem>,
    pub empty_folders: usize,
    pub zero_byte_files: usize,
    pub broken_links: usize,
    pub unreadable_folders: Vec<String>,
    pub truncated: bool,
}

pub const MAX_ITEMS: usize = 5000;

/// Names that only exist so a folder is kept (or an empty file is valid), so an empty file with one
/// of these names is not "clutter".
const INTENTIONALLY_EMPTY: &[&str] = &[".gitkeep", ".keep", ".gitattributes_keep", "__init__.py", ".nojekyll", ".placeholder", ".empty"];

/// Folders never walked into, and never listed.
const NEVER_ENTER: &[&str] = &[".git", "node_modules", ".svn", ".hg", "Library", ".Trash", "AppData", "$RECYCLE.BIN", "System Volume Information"];

fn is_litter(name: &str) -> bool {
    let n = name.to_lowercase();
    matches!(n.as_str(), ".ds_store" | "thumbs.db" | "desktop.ini" | ".localized") || n.starts_with("._")
}

fn mtime(md: &fs::Metadata) -> Option<i64> {
    md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}

/// What a folder turned out to hold.
struct Walked {
    /// Nothing that counts as content (litter and empty sub-folders only).
    empty: bool,
    /// The litter files found directly inside (for the note).
    litter: Vec<String>,
    /// The outermost empty folders found INSIDE this one (used when this folder is not empty).
    empty_children: Vec<(PathBuf, Vec<String>, Option<i64>)>,
}

/// Deepest folder nesting that is walked. Deeper than this is reported as unreadable (never as
/// empty), so a pathological tree cannot overflow the stack.
pub const MAX_DEPTH: usize = 256;

fn walk(dir: &Path, ctl: &ScanControl, rep: &mut TidyReport, found: &mut Vec<TidyItem>, depth: usize, max_depth: usize) -> Result<Walked, String> {
    if ctl.is_cancelled() {
        return Err("cancelled".into());
    }
    if depth > max_depth {
        rep.unreadable_folders.push(dir.to_string_lossy().into_owned());
        return Ok(Walked { empty: false, litter: vec![], empty_children: vec![] });
    }
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => {
            rep.unreadable_folders.push(dir.to_string_lossy().into_owned());
            // A folder that cannot be read is NEVER empty.
            return Ok(Walked { empty: false, litter: vec![], empty_children: vec![] });
        }
    };
    let mut empty = true;
    let mut litter = Vec::new();
    let mut empty_children: Vec<(PathBuf, Vec<String>, Option<i64>)> = Vec::new();
    for e in rd {
        let Ok(e) = e else {
            // An entry that cannot be listed: the folder cannot be proven empty.
            empty = false;
            continue;
        };
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(md) = fs::symlink_metadata(&path) else {
            empty = false;
            continue;
        };
        let ft = md.file_type();
        if ft.is_symlink() {
            empty = false; // a link is something, even a broken one
            if fs::metadata(&path).is_err() {
                // Target does not exist (or cannot be reached). Only a "not found" is called broken:
                // a permission problem on the target is not proof that the link is dead.
                let missing = matches!(fs::metadata(&path), Err(ref err) if err.kind() == std::io::ErrorKind::NotFound);
                if missing {
                    found.push(TidyItem {
                        path: path.clone(),
                        kind: TidyKind::BrokenLink,
                        note: "A link whose target no longer exists.".into(),
                        modified: mtime(&md),
                        target: fs::read_link(&path).ok().map(|t| t.to_string_lossy().into_owned()),
                    });
                }
            }
        } else if ft.is_dir() {
            if NEVER_ENTER.contains(&name.as_str()) {
                empty = false;
                continue;
            }
            let child = walk(&path, ctl, rep, found, depth + 1, max_depth)?;
            if child.empty {
                empty_children.push((path, child.litter, mtime(&md)));
            } else {
                empty = false;
                empty_children.extend(child.empty_children);
            }
        } else if ft.is_file() {
            if is_litter(&name) {
                litter.push(name);
                continue;
            }
            empty = false;
            if md.len() == 0 && !INTENTIONALLY_EMPTY.contains(&name.as_str()) {
                found.push(TidyItem {
                    path,
                    kind: TidyKind::ZeroByteFile,
                    note: "A file with nothing in it.".into(),
                    modified: mtime(&md),
                    target: None,
                });
            }
        } else {
            empty = false; // sockets, devices and the like: never "empty"
        }
    }
    Ok(Walked { empty, litter, empty_children })
}

/// Find empty folders, zero-byte files and broken links under `roots`. Cancel through `ctl`.
pub fn find_tidy(roots: &[PathBuf], ctl: &Arc<ScanControl>) -> Result<TidyReport, String> {
    find_tidy_with_depth(roots, ctl, MAX_DEPTH)
}

#[doc(hidden)]
pub fn find_tidy_with_depth(roots: &[PathBuf], ctl: &Arc<ScanControl>, max_depth: usize) -> Result<TidyReport, String> {
    let mut rep = TidyReport::default();
    let mut found: Vec<TidyItem> = Vec::new();
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    for r in roots {
        let c = crate::platform::canonicalize(r).map_err(|_| format!("Not a readable folder: {}", r.display()))?;
        if !c.is_dir() {
            return Err(format!("Not a folder: {}", r.display()));
        }
        // Overlapping roots: a folder inside an earlier root is already covered.
        if seen.iter().any(|s| crate::platform::path_starts_with(&c, s)) {
            continue;
        }
        seen.retain(|s| !crate::platform::path_starts_with(s, &c));
        seen.insert(c);
    }
    let mut roots_sorted: Vec<PathBuf> = seen.into_iter().collect();
    roots_sorted.sort();
    for root in &roots_sorted {
        let w = walk(root, ctl, &mut rep, &mut found, 0, max_depth)?;
        // A chosen root is never itself offered as "empty": the user chose it, so deleting it is
        // not a tidy-up. Its empty sub-folders are listed.
        for (path, litter, modified) in w.empty_children {
            found.push(TidyItem {
                path,
                kind: TidyKind::EmptyFolder,
                note: if litter.is_empty() { "A folder with nothing in it.".into() } else { format!("Holds nothing but {}.", litter.join(", ")) },
                modified,
                target: None,
            });
        }
        if w.empty {
            // the root itself is empty: say nothing about it (see above)
        }
    }
    found.sort_by(|a, b| a.kind_rank().cmp(&b.kind_rank()).then_with(|| a.path.cmp(&b.path)));
    found.dedup_by(|a, b| a.path == b.path && a.kind == b.kind);
    for it in &found {
        match it.kind {
            TidyKind::EmptyFolder => rep.empty_folders += 1,
            TidyKind::ZeroByteFile => rep.zero_byte_files += 1,
            TidyKind::BrokenLink => rep.broken_links += 1,
        }
    }
    if found.len() > MAX_ITEMS {
        found.truncate(MAX_ITEMS);
        rep.truncated = true;
    }
    rep.items = found;
    Ok(rep)
}

impl TidyItem {
    fn kind_rank(&self) -> u8 {
        match self.kind {
            TidyKind::BrokenLink => 0,
            TidyKind::ZeroByteFile => 1,
            TidyKind::EmptyFolder => 2,
        }
    }
}

/// One plain sentence that is always true.
pub fn tidy_headline(r: &TidyReport) -> String {
    if r.items.is_empty() {
        return "Nothing to tidy: no empty folders, empty files or broken links were found.".into();
    }
    let mut parts = Vec::new();
    if r.empty_folders > 0 { parts.push(format!("{} empty folder{}", r.empty_folders, if r.empty_folders == 1 { "" } else { "s" })); }
    if r.zero_byte_files > 0 { parts.push(format!("{} empty file{}", r.zero_byte_files, if r.zero_byte_files == 1 { "" } else { "s" })); }
    if r.broken_links > 0 { parts.push(format!("{} broken link{}", r.broken_links, if r.broken_links == 1 { "" } else { "s" })); }
    let mut s = format!("Found {}{}.", parts.join(", "), if r.truncated { " (more exist than are listed)" } else { "" });
    if !r.unreadable_folders.is_empty() {
        s.push_str(&format!(" {} folder{} could not be read, so the list may be incomplete.", r.unreadable_folders.len(), if r.unreadable_folders.len() == 1 { "" } else { "s" }));
    }
    s
}
