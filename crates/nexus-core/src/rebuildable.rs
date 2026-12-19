//! Rebuildable folders: `node_modules`, Rust `target`, Python virtual environments and similar
//! folders inside projects nobody has touched for a long time, with their size and the command that
//! creates them again.
//!
//! Read-only. This module only measures and describes; it never deletes, moves or runs anything,
//! and the command it shows is text for a person to read.
//!
//! The danger is calling someone's real folder "rebuildable". A folder named `build`, `target` or
//! `out` can hold hand-made work, so a folder is listed only when a project file next to it proves
//! what it is (`package.json` for `node_modules`, `Cargo.toml` for a Rust `target`, `pyvenv.cfg`
//! inside a virtual environment, and so on). A name alone is never enough.

use crate::control::ScanControl;
use serde::Serialize;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    NodeModules,
    RustTarget,
    MavenTarget,
    PythonVenv,
    GradleBuild,
    GradleCache,
    JsBuildOutput,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Rebuildable {
    pub path: PathBuf,
    pub kind: Kind,
    /// The project this belongs to (the folder that holds the proof file).
    pub project: PathBuf,
    pub bytes: u64,
    pub files: u64,
    /// The size is at least this much: part of the folder could not be read, or it was too big to
    /// measure completely.
    pub size_is_lower_bound: bool,
    /// Newest change (Unix seconds) among the project's own files, ignoring build output.
    pub project_last_touched: i64,
    pub days_idle: i64,
    /// The command a person would run to make it again. Text only: NEXUS never runs it.
    pub regenerate: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct RebuildableReport {
    /// Biggest first.
    pub items: Vec<Rebuildable>,
    /// Added up over everything listed.
    pub total_bytes: u64,
    /// Folders that could not be read, so the list may be missing some.
    pub unreadable_folders: Vec<String>,
    /// Candidates left out because the project's age could not be established. They are never
    /// guessed to be old.
    pub age_unknown: usize,
    /// More were found than listed.
    pub truncated: bool,
}

pub const MAX_ITEMS: usize = 2000;
/// Files looked at to decide when a project was last touched, and to measure one folder.
const MAX_AGE_FILES: usize = 100_000;
const MAX_MEASURE_ENTRIES: usize = 3_000_000;
const MAX_JSON_BYTES: u64 = 1024 * 1024;

/// Folders a scan never goes into at all (the same ones the normal scan skips).
const NEVER_DESCEND: &[&str] = &[".git", "Library", ".Trash", "AppData", "$RECYCLE.BIN", "System Volume Information"];

fn is_file(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.is_file()).unwrap_or(false)
}

fn read_json(p: &Path) -> Option<serde_json::Value> {
    let md = fs::symlink_metadata(p).ok()?;
    if !md.is_file() || md.len() > MAX_JSON_BYTES {
        return None;
    }
    let mut s = String::new();
    fs::File::open(p).ok()?.take(MAX_JSON_BYTES).read_to_string(&mut s).ok()?;
    serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()
}

/// What `dir` (a folder named `name`, inside `parent`) is, if a project file proves it.
/// Returns the kind and the command that makes it again.
fn classify(parent: &Path, name: &str, dir: &Path) -> Option<(Kind, String)> {
    let has = |f: &str| is_file(&parent.join(f));
    match name {
        "node_modules" => {
            if !has("package.json") {
                return None;
            }
            let cmd = if has("pnpm-lock.yaml") {
                "pnpm install"
            } else if has("yarn.lock") {
                "yarn install"
            } else if has("package-lock.json") {
                "npm ci"
            } else {
                "npm install"
            };
            Some((Kind::NodeModules, cmd.into()))
        }
        "target" => {
            if has("Cargo.toml") {
                Some((Kind::RustTarget, "cargo build".into()))
            } else if has("pom.xml") {
                Some((Kind::MavenTarget, "mvn package".into()))
            } else {
                None
            }
        }
        ".venv" | "venv" => {
            if !is_file(&dir.join("pyvenv.cfg")) {
                return None;
            }
            let cmd = if has("requirements.txt") {
                format!("python -m venv {name} && {name}/bin/pip install -r requirements.txt")
            } else {
                format!("python -m venv {name}  (then install what the project needs)")
            };
            Some((Kind::PythonVenv, cmd))
        }
        "build" if has("build.gradle") || has("build.gradle.kts") => Some((Kind::GradleBuild, "gradle build".into())),
        ".gradle" if has("build.gradle") || has("build.gradle.kts") || has("settings.gradle") || has("settings.gradle.kts") => {
            Some((Kind::GradleCache, "gradle build  (the cache is filled again)".into()))
        }
        "dist" | ".next" | "out" | "build" => {
            // Only when the project says how to build it: a `build` script in package.json.
            let pkg = read_json(&parent.join("package.json"))?;
            pkg.get("scripts")?.get("build")?.as_str()?;
            Some((Kind::JsBuildOutput, "npm run build".into()))
        }
        _ => None,
    }
}

/// Is `name` one of the folders that are build output (and so not "the project's own files")?
fn is_output_dir(name: &str) -> bool {
    crate::hub::IGNORED_DIRS.contains(&name)
}

/// The outermost folder at or above `project` (but not above the folders the user chose) that
/// holds a `.git` entry, if any. Git stores a folder's repository in `.git` (a folder, or a file for
/// a worktree or submodule), so its presence marks a repository root.
fn repository_root(project: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let limit: Vec<PathBuf> = roots.iter().filter_map(|r| crate::platform::canonicalize(r).ok()).collect();
    let mut found = None;
    let mut cur = Some(project);
    while let Some(d) = cur {
        if fs::symlink_metadata(d.join(".git")).is_ok() {
            found = Some(d.to_path_buf());
        }
        // Stop at the edge of what the user chose to look at.
        if limit.iter().any(|r| crate::platform::comparable(r) == crate::platform::comparable(d)) {
            break;
        }
        cur = d.parent();
    }
    found
}

/// Newest change among the project's own files (build output and dependency folders left out).
/// `None` when it cannot be established: too many files, or nothing readable.
fn project_last_touched(project: &Path, ctl: &ScanControl) -> Option<i64> {
    let mut newest: Option<i64> = None;
    let mut seen = 0usize;
    let mut stack = vec![project.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if ctl.is_cancelled() {
            return None;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(md) = fs::symlink_metadata(e.path()) else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if md.is_dir() {
                if !is_output_dir(&name) {
                    stack.push(e.path());
                }
            } else if md.is_file() {
                seen += 1;
                if seen > MAX_AGE_FILES {
                    return None; // too big to judge: never guessed to be old
                }
                if let Some(t) = mtime(&md) {
                    newest = Some(newest.map_or(t, |n| n.max(t)));
                }
            }
        }
    }
    newest
}

fn mtime(md: &fs::Metadata) -> Option<i64> {
    md.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}

/// (bytes, files, lower_bound). Links are neither followed nor counted.
fn measure(dir: &Path, ctl: &ScanControl, unreadable: &mut Vec<String>) -> (u64, u64, bool) {
    let (mut bytes, mut files, mut partial) = (0u64, 0u64, false);
    let mut entries = 0usize;
    let mut ids: HashSet<(u64, u64)> = HashSet::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if ctl.is_cancelled() {
            return (bytes, files, true);
        }
        let rd = match fs::read_dir(&d) {
            Ok(r) => r,
            Err(_) => {
                partial = true;
                unreadable.push(d.to_string_lossy().into_owned());
                continue;
            }
        };
        for e in rd.flatten() {
            entries += 1;
            if entries > MAX_MEASURE_ENTRIES {
                return (bytes, files, true);
            }
            let Ok(md) = fs::symlink_metadata(e.path()) else {
                partial = true;
                continue;
            };
            if md.is_dir() {
                stack.push(e.path());
            } else if md.is_file() {
                // A hard-linked file is one file on disk: count its storage once.
                if let Some(id) = crate::walk::file_identity(&md) {
                    if !ids.insert(id) {
                        continue;
                    }
                }
                bytes = bytes.saturating_add(md.len());
                files += 1;
            }
        }
    }
    (bytes, files, partial)
}

/// Find rebuildable folders under `roots` whose project has been idle at least `min_idle_days` and
/// whose size is at least `min_bytes`. `now` is Unix seconds.
pub fn find_rebuildable(roots: &[PathBuf], now: i64, min_idle_days: u32, min_bytes: u64, ctl: &Arc<ScanControl>) -> Result<RebuildableReport, String> {
    let mut rep = RebuildableReport::default();
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut candidates: Vec<(PathBuf, PathBuf, Kind, String)> = Vec::new(); // (dir, project, kind, regenerate)

    let mut stack: Vec<PathBuf> = Vec::new();
    for r in roots {
        let c = crate::platform::canonicalize(r).map_err(|_| format!("Not a readable folder: {}", r.display()))?;
        if !c.is_dir() {
            return Err(format!("Not a folder: {}", r.display()));
        }
        stack.push(c);
    }
    while let Some(dir) = stack.pop() {
        if ctl.is_cancelled() {
            return Err("cancelled".into());
        }
        if !seen_dirs.insert(crate::platform::comparable(&dir)) {
            continue; // the same folder reached twice (overlapping roots)
        }
        let rd = match fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => {
                rep.unreadable_folders.push(dir.to_string_lossy().into_owned());
                continue;
            }
        };
        for e in rd.flatten() {
            let Ok(md) = fs::symlink_metadata(e.path()) else { continue };
            if !md.is_dir() {
                continue; // links and files are never candidates, and links are never followed
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if NEVER_DESCEND.contains(&name.as_str()) {
                continue;
            }
            match classify(&dir, &name, &e.path()) {
                Some((kind, cmd)) => candidates.push((e.path(), dir.clone(), kind, cmd)), // and do not look inside it
                None => stack.push(e.path()),
            }
        }
    }

    let mut age_cache: std::collections::HashMap<PathBuf, Option<i64>> = std::collections::HashMap::new();
    for (path, project, kind, regenerate) in candidates {
        if ctl.is_cancelled() {
            return Err("cancelled".into());
        }
        // A project inside a Git repository is judged by the WHOLE repository: in a monorepo one
        // package can sit untouched for a year while the team works in the next one.
        let judged = repository_root(&project, roots).unwrap_or_else(|| project.clone());
        let touched = *age_cache.entry(judged.clone()).or_insert_with(|| project_last_touched(&judged, ctl));
        let Some(touched) = touched else {
            rep.age_unknown += 1;
            continue;
        };
        let days_idle = (now.saturating_sub(touched)).max(0) / 86_400;
        if days_idle < i64::from(min_idle_days) {
            continue;
        }
        let (bytes, files, partial) = measure(&path, ctl, &mut rep.unreadable_folders);
        if ctl.is_cancelled() {
            return Err("cancelled".into());
        }
        if bytes < min_bytes {
            continue;
        }
        if rep.items.len() >= MAX_ITEMS {
            rep.truncated = true;
            continue;
        }
        rep.items.push(Rebuildable { path, kind, project, bytes, files, size_is_lower_bound: partial, project_last_touched: touched, days_idle, regenerate });
    }
    rep.items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    rep.total_bytes = rep.items.iter().fold(0u64, |s, i| s.saturating_add(i.bytes));
    Ok(rep)
}
