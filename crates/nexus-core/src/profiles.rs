//! Scan profiles ("Work", "Downloads"): saved sets of folders scanned in one click, optionally
//! re-scanned on a schedule while NEXUS is running; and the once-a-week summary.
//!
//! A profile is only a list of folder paths and a schedule. It cannot run anything. Scheduled scans
//! are read-only (a scan never moves a file), run only while the app is open, and only for
//! profiles the user chose to schedule.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_PROFILES: usize = 12;
pub const MAX_FOLDERS_PER_PROFILE: usize = 24;
pub const MAX_NAME_CHARS: usize = 40;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Schedule {
    #[default]
    Off,
    Daily,
    Weekly,
}

impl Schedule {
    pub fn seconds(self) -> Option<i64> {
        match self {
            Schedule::Off => None,
            Schedule::Daily => Some(24 * 3600),
            Schedule::Weekly => Some(7 * 24 * 3600),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub folders: Vec<PathBuf>,
    #[serde(default)]
    pub schedule: Schedule,
    /// When this profile was last scanned (Unix seconds), by hand or by schedule.
    #[serde(default)]
    pub last_scanned: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

pub fn profiles_file(dir: &Path) -> PathBuf {
    dir.join("profiles.json")
}

/// A missing, damaged or oversized file means "no profiles"; loading never writes.
pub fn load_profiles(file: &Path) -> Profiles {
    let Ok(md) = std::fs::metadata(file) else { return Profiles::default() };
    if md.len() > 1024 * 1024 {
        return Profiles::default();
    }
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Profiles>(b.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(&b)).ok())
        .unwrap_or_default()
}

pub fn save_profiles(file: &Path, p: &Profiles) -> std::io::Result<()> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(p).map_err(std::io::Error::other)?)?;
    crate::platform::replace_file(&tmp, file)
}

fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).collect();
    n.trim().chars().take(MAX_NAME_CHARS).collect::<String>().trim().to_string()
}

/// Create or replace the profile with this name (case-insensitive). Every folder must exist and be
/// a folder; duplicates (also spelled differently) are dropped; limits apply.
pub fn upsert_profile(all: &mut Profiles, name: &str, folders: &[PathBuf], schedule: Schedule) -> Result<(), String> {
    let name = clean_name(name);
    if name.is_empty() {
        return Err("Give the profile a name.".into());
    }
    if folders.is_empty() {
        return Err("Add at least one folder to the profile.".into());
    }
    let mut clean: Vec<PathBuf> = Vec::new();
    for f in folders {
        let c = crate::platform::canonicalize(f).map_err(|_| format!("Not a readable folder: {}", f.display()))?;
        if !c.is_dir() {
            return Err(format!("Not a folder: {}", f.display()));
        }
        let key = crate::platform::comparable(&c);
        if !clean.iter().any(|x| crate::platform::comparable(x) == key) {
            clean.push(c);
        }
    }
    if clean.len() > MAX_FOLDERS_PER_PROFILE {
        return Err(format!("A profile can hold up to {MAX_FOLDERS_PER_PROFILE} folders."));
    }
    let lname = name.to_lowercase();
    if let Some(p) = all.profiles.iter_mut().find(|p| p.name.to_lowercase() == lname) {
        p.name = name;
        p.folders = clean;
        p.schedule = schedule;
        return Ok(());
    }
    if all.profiles.len() >= MAX_PROFILES {
        return Err(format!("You can keep up to {MAX_PROFILES} profiles. Delete one first."));
    }
    all.profiles.push(Profile { name, folders: clean, schedule, last_scanned: None });
    Ok(())
}

pub fn delete_profile(all: &mut Profiles, name: &str) -> bool {
    let l = name.to_lowercase();
    let before = all.profiles.len();
    all.profiles.retain(|p| p.name.to_lowercase() != l);
    all.profiles.len() != before
}

pub fn find_profile<'a>(all: &'a Profiles, name: &str) -> Option<&'a Profile> {
    let l = name.to_lowercase();
    all.profiles.iter().find(|p| p.name.to_lowercase() == l)
}

pub fn mark_scanned(all: &mut Profiles, name: &str, now: i64) {
    let l = name.to_lowercase();
    if let Some(p) = all.profiles.iter_mut().find(|p| p.name.to_lowercase() == l) {
        p.last_scanned = Some(now);
    }
}

/// Which profile (if any) is due for a scheduled scan right now.
///
/// Due = it has a schedule, and either was never scanned or its interval has passed. A clock that
/// moved backwards (last scan "in the future") counts as due, so a wrong date can never freeze a
/// schedule forever. At most ONE is returned, the most overdue, so several never start together.
pub fn next_due(all: &Profiles, now: i64) -> Option<&Profile> {
    all.profiles
        .iter()
        .filter_map(|p| {
            let every = p.schedule.seconds()?;
            let overdue = match p.last_scanned {
                None => i64::MAX,
                Some(t) if t > now => i64::MAX - 1,
                Some(t) => {
                    // saturating: a damaged file with an absurd date must not be able to panic
                    let since = now.saturating_sub(t);
                    if since >= every { since - every } else { return None }
                }
            };
            Some((overdue, p))
        })
        .max_by_key(|(o, p)| (*o, std::cmp::Reverse(p.name.to_lowercase())))
        .map(|(_, p)| p)
}

// ---------------------------------------------------------------- weekly summary

/// The week number (days since 1970 / 7), in local-time-free UTC days: stable, comparable.
pub fn week_of(unix: i64) -> i64 {
    unix.div_euclid(86_400).div_euclid(7)
}

/// Show the summary at most once per week, only when it is switched on, and never for a week that
/// already had one. `last_week` in the future (clock moved back) does not block this week forever.
pub fn summary_due(enabled: bool, last_week: Option<i64>, now: i64) -> bool {
    if !enabled {
        return false;
    }
    let w = week_of(now);
    match last_week {
        None => true,
        Some(l) if l > w => true,
        Some(l) => l < w,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SummaryFacts {
    pub projects_at_risk: usize,
    pub reclaimable_bytes: u64,
    pub new_large_files: usize,
    pub rules_waiting: usize,
    pub disk_low: bool,
}

/// The notification text: (title, body). Short, plain, and only things that are true; `None` when
/// there is nothing worth interrupting for.
pub fn summary_text(f: &SummaryFacts) -> Option<(String, String)> {
    let mut parts: Vec<String> = Vec::new();
    if f.disk_low {
        parts.push("your disk is getting full".into());
    }
    if f.projects_at_risk > 0 {
        parts.push(format!(
            "{} project{} with work that exists only on this computer",
            f.projects_at_risk,
            if f.projects_at_risk == 1 { "" } else { "s" }
        ));
    }
    if f.rules_waiting > 0 {
        parts.push(format!("{} file{} waiting for your rules", f.rules_waiting, if f.rules_waiting == 1 { "" } else { "s" }));
    }
    if f.reclaimable_bytes >= 100 * 1024 * 1024 {
        parts.push(format!("{} in duplicate copies", human(f.reclaimable_bytes)));
    }
    if f.new_large_files > 0 {
        parts.push(format!("{} new large file{}", f.new_large_files, if f.new_large_files == 1 { "" } else { "s" }));
    }
    if parts.is_empty() {
        return None;
    }
    let mut body = parts.join("; ");
    if let Some(first) = body.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    body.push('.');
    Some(("NEXUS weekly summary".into(), body))
}

fn human(n: u64) -> String {
    let u = ["B", "KB", "MB", "GB", "TB", "PB"];
    let (mut v, mut i) = (n as f64, 0usize);
    while v >= 1024.0 && i < u.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", u[i])
}

static WRITE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Change the profiles safely: under a lock, re-read the file as it is NOW, apply `change`, save.
/// Never save a copy loaded earlier; the scheduler and the interface both write this file.
pub fn update_profiles(file: &Path, change: impl FnOnce(&mut Profiles)) -> std::io::Result<Profiles> {
    let _g = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut p = load_profiles(file);
    change(&mut p);
    save_profiles(file, &p)?;
    Ok(p)
}
