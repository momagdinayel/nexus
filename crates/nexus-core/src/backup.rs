//! "Is this only on this laptop?" For each project: is there a copy somewhere else, and is the
//! latest work in it? Uses only what Git records on disk, the project's own file dates and the
//! folder the project lives in. It cannot see Time Machine, an external drive or a company backup,
//! so it never says "not backed up": it says what it FOUND ("no Git remote, not in a synced folder").

use crate::hub::{hygiene_all, read_git_info, Hygiene};
use crate::projects::Project;
use crate::walk::FileEntry;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Most worrying first when sorted.
    AtRisk,
    Unknown,
    Watch,
    Ok,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BackupItem {
    pub path: PathBuf,
    pub name: String,
    pub risk: Risk,
    pub reasons: Vec<String>,
}

/// Everything the decision needs, gathered separately so the decision is a pure function.
#[derive(Debug, Clone, Default)]
pub struct BackupFacts {
    pub has_git: bool,
    pub has_remote: bool,
    pub changed: Option<usize>,
    /// Commits not pushed; `None` = no upstream to compare with (or not checked).
    pub unpushed: Option<usize>,
    pub last_modified: Option<i64>,
    pub synced_by: Option<&'static str>,
    /// Why git could not be asked (refused config, git missing, timeout).
    pub problem: Option<String>,
}

const STALE_DAYS: i64 = 14;

pub fn classify(f: &BackupFacts, now: i64) -> (Risk, Vec<String>) {
    let mut why: Vec<String> = Vec::new();
    let age_days = f.last_modified.map(|m| (now.saturating_sub(m)) / 86_400);

    if !f.has_git {
        return match f.synced_by {
            Some(p) => {
                why.push(format!("Not under Git, but inside your {p} folder, so a synced copy likely exists (without history)."));
                (Risk::Watch, why)
            }
            None => {
                why.push("Not under Git and not in a synced folder: no other copy was found.".into());
                (Risk::AtRisk, why)
            }
        };
    }
    if let Some(p) = &f.problem {
        why.push(p.clone());
        // What we CAN tell without git still counts
        if !f.has_remote && f.synced_by.is_none() {
            why.push("No Git remote and not in a synced folder.".into());
            return (Risk::AtRisk, why);
        }
        return (Risk::Unknown, why);
    }
    if !f.has_remote {
        return match f.synced_by {
            Some(p) => {
                why.push(format!("Has Git history but no remote; a synced copy likely exists in {p}."));
                (Risk::Watch, why)
            }
            None => {
                why.push("Has Git history but no remote and is not in a synced folder: it exists only on this computer.".into());
                (Risk::AtRisk, why)
            }
        };
    }
    // From here the project has a remote. Start calm and only ever make the verdict worse.
    // `Risk` sorts worst-first, so "worse" means a smaller value.
    let mut risk = Risk::Ok;
    let mut worsen = |to: Risk| risk = risk.min(to);
    if let Some(n) = f.unpushed.filter(|n| *n > 0) {
        why.push(format!("{n} commit{} not pushed to the remote.", if n == 1 { "" } else { "s" }));
        worsen(Risk::AtRisk);
    }
    if let Some(n) = f.changed.filter(|n| *n > 0) {
        let file_word = if n == 1 { "file" } else { "files" };
        match age_days {
            Some(d) if d >= STALE_DAYS => {
                why.push(format!("{n} {file_word} with uncommitted changes, last touched {d} days ago."));
                worsen(Risk::AtRisk);
            }
            _ => {
                why.push(format!("{n} {file_word} with uncommitted changes."));
                worsen(Risk::Watch);
            }
        }
    }
    if f.unpushed.is_none() && risk == Risk::Ok {
        why.push("The current branch has no upstream, so there is nothing to compare it with.".into());
        risk = Risk::Watch;
    }
    if why.is_empty() {
        why.push("Pushed, and nothing uncommitted.".into());
    }
    (risk, why)
}

/// Which sync service holds this path, judged from where it lives under the home folder. Only the
/// standard places count (a project merely NAMED "Dropbox" elsewhere does not).
pub fn synced_provider(path: &Path, home: &Path) -> Option<&'static str> {
    let rel = crate::platform::path_strip_prefix(path, home)?;
    let comps: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect();
    let first = comps.first()?.as_str();
    let second = comps.get(1).map(|s| s.as_str()).unwrap_or("");
    let by = |s: &str| -> Option<&'static str> {
        if s.starts_with("onedrive") {
            Some("OneDrive")
        } else if s == "dropbox" || s.starts_with("dropbox-") || s.starts_with("dropbox (") {
            Some("Dropbox")
        } else if s == "google drive" || s.starts_with("googledrive") || s.starts_with("google drive") {
            Some("Google Drive")
        } else if s == "icloud drive" || s == "com~apple~clouddocs" {
            Some("iCloud Drive")
        } else if s == "box" || s == "box sync" {
            Some("Box")
        } else {
            None
        }
    };
    if first == "library" {
        // macOS: ~/Library/CloudStorage/<provider>... and ~/Library/Mobile Documents/com~apple~CloudDocs
        let third = comps.get(2).map(|s| s.as_str()).unwrap_or("");
        return match second {
            "cloudstorage" => by(third),
            "mobile documents" => by(third),
            _ => None,
        };
    }
    by(first)
}

/// Check every project from the last scan. Runs guarded read-only git (in parallel, with a time
/// limit) for the git ones; the rest is from the scan's own file list.
pub fn backup_check(projects: &[Project], files: &[FileEntry], home: &Path, now: i64) -> Vec<BackupItem> {
    let git: Vec<&Path> = projects.iter().filter(|p| p.has_git).map(|p| p.path.as_path()).collect();
    let hy: Vec<Hygiene> = hygiene_all(&git);
    let mut out: Vec<BackupItem> = projects
        .iter()
        .map(|p| {
            let h = hy.iter().find(|h| h.path == p.path);
            let facts = BackupFacts {
                has_git: p.has_git,
                has_remote: p.has_git && read_git_info(&p.path).is_some_and(|g| g.remote.is_some()),
                changed: h.and_then(|h| h.changed),
                unpushed: h.and_then(|h| h.unpushed),
                last_modified: crate::hub::project_last_modified(p, files),
                synced_by: synced_provider(&p.path, home),
                problem: h.and_then(|h| h.problem.clone()),
            };
            let (risk, reasons) = classify(&facts, now);
            BackupItem { path: p.path.clone(), name: p.name.clone(), risk, reasons }
        })
        .collect();
    out.sort_by(|a, b| a.risk.cmp(&b.risk).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())).then(a.path.cmp(&b.path)));
    out
}
