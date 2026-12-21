//! Protected folders: places NEXUS is told to leave alone. A scan does not list what is inside, and
//! neither archiving nor an auto-organize rule will ever move a file from there. Only ever makes NEXUS
//! do LESS. Stored in one small file in NEXUS's data folder.

use crate::archive::{plan_archive, ArchivePlan, Rejected};
use crate::platform::{comparable, path_starts_with};
use crate::rules::{plan_rules, RulePlan, RuleSet};
use crate::walk::{FileEntry, WalkResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_PROTECTED: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Protected {
    #[serde(default)]
    pub paths: Vec<PathBuf>,
}

pub fn protected_file(dir: &Path) -> PathBuf {
    dir.join("protected.json")
}

/// Missing means none; damaged is an ERROR, because protection must never silently turn itself off.
/// A load never writes, so a damaged file is left for the user to see.
pub fn try_load_protected(file: &Path) -> Result<Protected, String> {
    const DAMAGED: &str = "The list of protected folders could not be read, so nothing was done. Fix or remove protected.json in NEXUS's data folder.";
    let md = match std::fs::metadata(file) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Protected::default()),
        Err(_) => return Err(DAMAGED.into()),
    };
    if md.len() > 1024 * 1024 {
        return Err(DAMAGED.into());
    }
    let b = std::fs::read(file).map_err(|_| DAMAGED.to_string())?;
    serde_json::from_slice::<Protected>(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).map_err(|_| DAMAGED.to_string())
}

/// Like `try_load_protected`, for display only: damaged shows as empty (never use it to decide what may move).
pub fn load_protected(file: &Path) -> Protected {
    try_load_protected(file).unwrap_or_default()
}

pub fn save_protected(file: &Path, p: &Protected) -> std::io::Result<()> {
    crate::platform::write_atomic(file, &serde_json::to_vec_pretty(p).map_err(std::io::Error::other)?)
}

pub fn add_protected(p: &mut Protected, path: &Path) -> Result<(), String> {
    let c = crate::platform::canonicalize(path).map_err(|_| "That folder could not be found.".to_string())?;
    if !c.is_dir() {
        return Err("Only folders can be protected.".into());
    }
    let key = comparable(&c);
    if p.paths.iter().any(|x| comparable(x) == key) {
        return Ok(());
    }
    if p.paths.len() >= MAX_PROTECTED {
        return Err(format!("You can protect up to {MAX_PROTECTED} folders. Remove one first."));
    }
    p.paths.push(c);
    Ok(())
}

pub fn remove_protected(p: &mut Protected, path: &Path) {
    // Either spelling of the same folder removes it (`/var/x` and `/private/var/x` on a Mac).
    let key = comparable(path);
    let canon = crate::platform::canonicalize(path).ok().map(|c| comparable(&c));
    p.paths.retain(|x| comparable(x) != key && Some(comparable(x)) != canon);
}

impl Protected {
    /// Is this path a protected folder or anything inside one? Whole path parts, so `Taxes-old` is not `Taxes`.
    pub fn covers(&self, path: &Path) -> bool {
        self.paths.iter().any(|p| path_starts_with(path, p))
    }

    /// Remove protected files from a finished walk. Returns how many were left out.
    pub fn filter_walk(&self, w: &mut WalkResult) -> usize {
        if self.paths.is_empty() {
            return 0;
        }
        let before = w.files.len();
        w.files.retain(|f| !self.covers(&f.path));
        w.git_roots.retain(|g| !self.covers(g));
        before - w.files.len()
    }
}

/// `plan_archive`, but a file inside a protected folder is refused with a reason.
pub fn plan_archive_protected(paths: &[PathBuf], allowed_roots: &[PathBuf], archive_root: &Path, prot: &Protected) -> ArchivePlan {
    let (blocked, open): (Vec<&PathBuf>, Vec<&PathBuf>) =
        paths.iter().partition(|p| prot.covers(p) || crate::platform::canonicalize(p).map(|c| prot.covers(&c)).unwrap_or(false));
    let open: Vec<PathBuf> = open.into_iter().cloned().collect();
    let mut plan = plan_archive(&open, allowed_roots, archive_root);
    for p in blocked {
        plan.rejected.push(Rejected { path: p.clone(), reason: "it is inside a protected folder, so it was left alone".into() });
    }
    plan
}

/// `plan_rules`, but files inside a protected folder are skipped with a reason.
pub fn plan_rules_protected(set: &RuleSet, files: &[FileEntry], now: i64, prot: &Protected) -> RulePlan {
    let mut plan = plan_rules(set, files, now);
    let mut kept = Vec::with_capacity(plan.moves.len());
    for m in std::mem::take(&mut plan.moves) {
        if prot.covers(&m.from) {
            plan.skipped.push(Rejected { path: m.from, reason: format!("{}: it is inside a protected folder, so it was left alone", m.rule) });
        } else {
            kept.push(m);
        }
    }
    plan.total_bytes = kept.iter().fold(0u64, |a, m| a.saturating_add(m.size));
    plan.moves = kept;
    plan
}
