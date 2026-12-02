//! Auto-organize rules: "files like THIS in THAT folder go to THERE".
//!
//! Safety model (the point of this module):
//! - Rules only MOVE files; nothing is ever deleted or overwritten.
//! - `plan_rules` is a pure preview. Nothing is touched until the plan is executed.
//! - A rule must have at least one condition, so "move everything" is impossible.
//! - A rule only looks at files directly inside its watched folder (not subfolders), and
//!   never at files inside a software project folder or at hidden/noise files.
//! - A move is dropped (with a reason) if the destination already has that name; the
//!   file is never renamed or overwritten.
//! - Executed plans use the archive journal, so `undo_batch` restores them.
//! - Unknown fields in a rules file are an error, not silently ignored.

use crate::archive::{
    execute_archive_labeled, new_batch_id, ArchivePlan, ExecResult, PlannedMove, Rejected,
};
use crate::noise::is_noise;
use crate::platform::canonical_or_self;
use crate::walk::FileEntry;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub name: String,
    pub enabled: bool,
    /// Folder to look in (only its direct files). `~` is expanded.
    pub watch: String,
    /// File extensions without the dot, case-insensitive: ["pdf", "docx"].
    #[serde(default)]
    pub extensions: Vec<String>,
    /// All of these words must appear in the file name (case-insensitive).
    #[serde(default)]
    pub name_contains: Vec<String>,
    /// Only files at least this many days old (by modified time).
    #[serde(default)]
    pub older_than_days: Option<u32>,
    /// Only files at least this large.
    #[serde(default)]
    pub min_size_mb: Option<u64>,
    /// Destination folder. `~` is expanded. Created if missing.
    pub move_to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RulePlan {
    pub batch_id: String,
    pub moves: Vec<RuleMove>,
    pub skipped: Vec<Rejected>,
    /// Problems with the rules themselves (shown to the user, rule is not applied).
    pub rule_errors: Vec<String>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleMove {
    pub rule: String,
    pub from: PathBuf,
    pub to: PathBuf,
    pub size: u64,
}

pub fn expand_home(s: &str) -> PathBuf {
    if s == "~" {
        return crate::platform::home_dir();
    }
    if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
        return crate::platform::home_dir().join(rest);
    }
    PathBuf::from(s)
}

pub fn parse_rules(json: &str) -> Result<RuleSet, String> {
    // Windows Notepad and PowerShell 5 write a UTF-8 byte-order mark, which serde_json rejects.
    let json = json.strip_prefix('\u{feff}').unwrap_or(json);
    serde_json::from_str(json).map_err(|e| format!("rules file is not valid: {e}"))
}

pub fn rules_file_path() -> PathBuf {
    crate::platform::data_dir().join("rules.json")
}

/// Missing file = no rules. A broken file is an error (never silently "no rules").
pub fn load_rules(path: &Path) -> Result<RuleSet, String> {
    match fs::read_to_string(path) {
        Ok(s) => parse_rules(&s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(RuleSet::default()),
        Err(e) => Err(format!("cannot read rules file: {e}")),
    }
}

pub fn save_rules(path: &Path, set: &RuleSet) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(set).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    crate::platform::replace_file(&tmp, path).map_err(|e| e.to_string())
}

/// Starter rules for the user's own situation. Disabled, so nothing happens until the
/// user reviews and turns them on.
pub fn example_rules() -> RuleSet {
    RuleSet {
        rules: vec![
            Rule {
                name: "Old installers".into(),
                enabled: false,
                watch: "~/Downloads".into(),
                extensions: vec!["dmg".into(), "pkg".into()],
                name_contains: vec![],
                older_than_days: Some(30),
                min_size_mb: None,
                move_to: "~/Downloads/_Review/Installers".into(),
            },
            Rule {
                name: "Postman collections".into(),
                enabled: false,
                watch: "~/Downloads".into(),
                extensions: vec!["json".into()],
                name_contains: vec!["postman".into()],
                older_than_days: None,
                min_size_mb: None,
                move_to: "~/Work/ACA/Postman".into(),
            },
        ],
    }
}

/// Directories (from the scan) that contain a project marker. Files inside them are
/// never touched by rules.
fn project_dirs(files: &[FileEntry]) -> HashSet<PathBuf> {
    files
        .iter()
        .filter(|f| {
            f.path
                .file_name()
                .and_then(|n| n.to_str())
                .map(crate::projects::is_project_marker)
                .unwrap_or(false)
        })
        .filter_map(|f| f.path.parent().map(|p| p.to_path_buf()))
        .collect()
}

fn validate(rule: &Rule) -> Vec<String> {
    let mut e = Vec::new();
    if rule.name.trim().is_empty() {
        e.push("a rule has no name".to_string());
    }
    let n = &rule.name;
    if rule.extensions.is_empty()
        && rule.name_contains.is_empty()
        && rule.older_than_days.is_none()
        && rule.min_size_mb.is_none()
    {
        e.push(format!("'{n}': needs at least one condition (extensions, name_contains, older_than_days or min_size_mb). A rule that matches every file is not allowed."));
    }
    if rule.extensions.iter().any(|x| x.trim().is_empty() || x.contains('.') || x.contains('/')) {
        e.push(format!("'{n}': extensions are written without a dot, like \"pdf\""));
    }
    if rule.name_contains.iter().any(|x| x.trim().is_empty()) {
        e.push(format!("'{n}': name_contains has an empty word"));
    }
    if rule.watch.trim().is_empty() || rule.move_to.trim().is_empty() {
        e.push(format!("'{n}': watch and move_to are required"));
    } else if !expand_home(&rule.watch).is_absolute() || !expand_home(&rule.move_to).is_absolute() {
        // A relative folder would be resolved against whatever directory the program was
        // started from (different for the app, the CLI and a login item), so it is refused.
        e.push(format!("'{n}': watch and move_to must be a full path (or start with ~/)"));
    }
    e
}

fn matches(rule: &Rule, f: &FileEntry, now: i64) -> bool {
    let Some(name) = f.path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_lowercase();
    if !rule.extensions.is_empty() {
        let ext = f
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !rule.extensions.iter().any(|x| x.to_lowercase() == ext) {
            return false;
        }
    }
    if !rule.name_contains.iter().all(|w| lower.contains(&w.to_lowercase())) {
        return false;
    }
    if let Some(days) = rule.older_than_days {
        let age_days = (now - f.mtime).max(0) / 86_400;
        if age_days < days as i64 {
            return false;
        }
    }
    if let Some(mb) = rule.min_size_mb {
        // A threshold too big to count in bytes is bigger than any file: nothing matches. (A plain
        // `mb * 1024 * 1024` wraps around in a release build, so 2^44 MB would become 0 bytes and
        // match every file, and it panics in a debug build.)
        match mb.checked_mul(1024 * 1024) {
            Some(bytes) if f.size >= bytes => {}
            _ => return false,
        }
    }
    true
}

/// Direct files of each folder the enabled rules watch, plus the marker-file check the
/// project protection needs. Rules only ever look at direct children, so this is all the
/// data planning needs, and it is far cheaper than a recursive scan (it is what the menu-bar
/// monitor runs on every change).
pub fn list_watched_files(set: &RuleSet) -> Vec<FileEntry> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    for rule in set.rules.iter().filter(|r| r.enabled) {
        let dir = canonical_or_self(&expand_home(&rule.watch));
        if !seen.insert(dir.clone()) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if !md.is_file() {
                continue; // folders and symlinks-to-folders are not listed
            }
            // Online-only cloud files and Windows hidden/system files are never offered.
            let fname = e.file_name().to_string_lossy().into_owned();
            if crate::platform::is_cloud_placeholder(&md, &fname) || crate::platform::is_hidden_or_system(&md) {
                continue;
            }
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            out.push(FileEntry { path: e.path(), size: md.len(), mtime, identity: None });
        }
    }
    out
}

/// Build a preview of everything the enabled rules would move. Touches nothing.
///
/// `files` must come from a scan that covers each rule's `watch` folder; files outside
/// every watched folder are simply never matched. `now` is unix seconds (pass
/// `now_unix()`; tests pass a fixed value).
pub fn plan_rules(set: &RuleSet, files: &[FileEntry], now: i64) -> RulePlan {
    let mut plan = RulePlan {
        batch_id: new_batch_id(),
        moves: Vec::new(),
        skipped: Vec::new(),
        rule_errors: Vec::new(),
        total_bytes: 0,
    };
    let projects = project_dirs(files);
    let mut claimed: HashSet<PathBuf> = HashSet::new(); // a file moves at most once
    let mut dest_taken: HashSet<PathBuf> = HashSet::new(); // two files never share a target

    for rule in set.rules.iter().filter(|r| r.enabled) {
        let errs = validate(rule);
        if !errs.is_empty() {
            plan.rule_errors.extend(errs);
            continue;
        }
        let watch = canonical_or_self(&expand_home(&rule.watch));
        let dest_dir = canonical_or_self(&expand_home(&rule.move_to));
        if dest_dir == watch {
            plan.rule_errors.push(format!("'{}': watch and move_to are the same folder", rule.name));
            continue;
        }
        if !watch.is_dir() {
            plan.rule_errors.push(format!("'{}': folder not found: {}", rule.name, rule.watch));
            continue;
        }

        for f in files {
            // Direct children of the watched folder only.
            if f.path.parent().map(crate::platform::comparable).as_deref() != Some(crate::platform::comparable(&watch).as_path()) {
                continue;
            }
            let name = f.path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            let name_s = name.to_string_lossy().to_string();
            if name_s.starts_with('.') || is_noise(&f.path) {
                continue; // hidden and system files are never moved
            }
            if claimed.contains(&f.path) || !matches(rule, f, now) {
                continue;
            }
            let skip = |plan: &mut RulePlan, why: &str| {
                plan.skipped.push(Rejected { path: f.path.clone(), reason: format!("{}: {why}", rule.name) })
            };
            if projects.contains(&watch) {
                skip(&mut plan, "the folder is a software project");
                continue;
            }
            // Symlinks are never moved.
            match fs::symlink_metadata(&f.path) {
                Ok(m) if m.file_type().is_symlink() => {
                    skip(&mut plan, "symlinks are never moved");
                    continue;
                }
                Ok(m) if !m.is_file() => continue,
                Err(_) => {
                    skip(&mut plan, "file no longer exists");
                    continue;
                }
                _ => {}
            }
            let to = dest_dir.join(&name);
            if to.exists() || dest_taken.contains(&to) {
                skip(&mut plan, "a file with that name already exists in the destination");
                continue;
            }
            dest_taken.insert(to.clone());
            claimed.insert(f.path.clone());
            plan.total_bytes += f.size;
            plan.moves.push(RuleMove { rule: rule.name.clone(), from: f.path.clone(), to, size: f.size });
        }
    }
    plan
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Execute a plan through the archive journal so the whole batch can be undone.
/// `journal_root` is only where the journal lives (the app's archive folder).
pub fn execute_rule_plan(plan: &RulePlan, journal_root: &Path) -> Result<ExecResult, String> {
    let ap = ArchivePlan {
        batch_id: plan.batch_id.clone(),
        moves: plan
            .moves
            .iter()
            .map(|m| PlannedMove { from: m.from.clone(), to: m.to.clone(), size: m.size })
            .collect(),
        rejected: Vec::new(),
        total_bytes: plan.total_bytes,
    };
    let names: Vec<&str> = {
        let mut v: Vec<&str> = plan.moves.iter().map(|m| m.rule.as_str()).collect();
        v.sort();
        v.dedup();
        v
    };
    execute_archive_labeled(&ap, journal_root, Some(format!("Rules: {}", names.join(", "))))
}
