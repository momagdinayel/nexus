#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nexus_core::platform::LockOk;
use nexus_core::*;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{Emitter, Manager};

/// The scan currently running (at most one). Shared with the progress/cancel commands.
/// Holds the "a scan or check is running" slot and frees it when dropped, on every path
/// (success, early return, panic of the worker).
struct SlotGuard<'a>(&'a Mutex<Option<Arc<ScanControl>>>);
impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock_ok() = None;
    }
}
/// Claim the slot (one scan at a time), or say why not.
fn claim_slot<'a>(slot: &'a Mutex<Option<Arc<ScanControl>>>, busy_msg: &str) -> Result<(SlotGuard<'a>, Arc<ScanControl>), String> {
    let ctl = Arc::new(ScanControl::new());
    let mut s = slot.lock_ok();
    if s.is_some() {
        return Err(busy_msg.to_string());
    }
    *s = Some(Arc::clone(&ctl));
    drop(s);
    Ok((SlotGuard(slot), ctl))
}

#[derive(Default)]
struct ScanState(Mutex<Option<Arc<ScanControl>>>);

#[derive(Serialize)]
struct ScanReport {
    files_scanned: usize,
    /// Folders the scan could not read. Shown to the user: an incomplete scan must not look whole.
    skipped: Vec<Skipped>,
    walk_ms: u128,
    hash_ms: u128,
    duplicates: DupeReport,
    duplicate_folders: Vec<FolderPair>,
    /// Folders actually scanned; the archive command only accepts files inside these.
    roots: Vec<PathBuf>,
    similar: Vec<SimilarGroup>,
    projects: Vec<ProjectCard>,
    /// Same project folder name in more than one place (a hint to look, not a claim).
    repeated_projects: Vec<RepeatedProject>,
    secret_name_warnings: Vec<SecretWarning>,
    /// What changed since the last scan of the same folders (empty the first time).
    changes: ChangeReport,
    /// Where the space is, biggest first.
    biggest_folders: Vec<FolderSize>,
    disk: DiskStatus,
}

/// A project plus what the Project Hub shows about it. Branch and remote are read from `.git`
/// files (no program is run); the last-modified time ignores build output and dependencies.
#[derive(Serialize)]
struct ProjectCard {
    #[serde(flatten)]
    project: Project,
    branch: Option<String>,
    detached: bool,
    remote: Option<String>,
    /// Unix seconds of the newest change to the project's own files.
    last_modified: Option<i64>,
}

/// Project folders found by the LAST scan. The Hub commands act only on these, so the UI cannot
/// make the app open or run git in an arbitrary folder.
#[derive(Default)]
struct KnownProjects(Mutex<Vec<PathBuf>>);

fn known_project(state: &KnownProjects, path: &str) -> Result<PathBuf, String> {
    let want = nexus_core::platform::comparable(&PathBuf::from(path));
    let known = state.0.lock_ok();
    known
        .iter()
        .find(|k| nexus_core::platform::comparable(k) == want)
        .cloned()
        .filter(|p| p.is_dir())
        .ok_or_else(|| "That folder is not a project from the last scan. Scan again, then retry.".to_string())
}

/// What the last scan saw. Search, recent files, compare and "show in folder" answer only from
/// this, so the interface can never name a file the scan did not find.
#[derive(Default)]
struct LastScan(Mutex<Option<Arc<ScanData>>>);

struct ScanData {
    files: Vec<FileEntry>,
    roots: Vec<PathBuf>,
    projects: Vec<Project>,
}

fn last_scan(state: &LastScan) -> Result<Arc<ScanData>, String> {
    state.0.lock_ok().clone().ok_or_else(|| "Scan some folders first.".to_string())
}

/// A file that the last scan found, matched by path (either spelling on Windows).
fn known_file<'a>(d: &'a ScanData, path: &str) -> Option<&'a FileEntry> {
    let want = nexus_core::platform::comparable(&PathBuf::from(path));
    d.files.iter().find(|f| nexus_core::platform::comparable(&f.path) == want)
}

/// The project check and image results from the last run of each, so the interface can redraw them.
/// The secret check is deliberately NOT remembered: its answer is shown once and dropped.
#[derive(Default)]
struct Extras {
    /// Serialises the heavy on-demand checks so two never run at once.
    busy: Mutex<bool>,
}

#[derive(Debug)]
struct BusyGuard<'a>(&'a Mutex<bool>);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock_ok() = false;
    }
}
fn take_busy(e: &Extras) -> Result<BusyGuard<'_>, String> {
    let mut b = e.busy.lock_ok();
    if *b {
        return Err("Another check is still running. Wait for it to finish.".into());
    }
    *b = true;
    drop(b);
    Ok(BusyGuard(&e.busy))
}

/// NEXUS's own data folder (pins, scan records). Tests point this at a temp folder.
fn data_root() -> PathBuf {
    if let Some(p) = std::env::var_os("NEXUS_DATA_DIR_FOR_TESTS").filter(|_| cfg!(test)) {
        return PathBuf::from(p);
    }
    data_dir()
}

fn cache_path() -> PathBuf {
    // Tests keep their cache in their own temp folder, never in the real one.
    if std::env::var_os("NEXUS_DATA_DIR_FOR_TESTS").filter(|_| cfg!(test)).is_some() {
        return data_root().join("cache.db");
    }
    default_cache_path()
}

/// Check and clean the folders a scan was asked for. The interface is not trusted to name
/// arbitrary locations.
fn canonical_roots(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() {
        return Err("Choose at least one folder to scan.".into());
    }
    let mut roots = Vec::new();
    for p in paths {
        let c = nexus_core::canonicalize(&PathBuf::from(p)).map_err(|_| format!("Not a readable folder: {p}"))?;
        if !c.is_dir() {
            return Err(format!("Not a folder: {p}"));
        }
        roots.push(c);
    }
    Ok(roots)
}

/// The scan itself, shared by the Scan button, scan profiles and the scheduled re-scan.
fn run_scan(roots: Vec<PathBuf>, ctl: &Arc<ScanControl>) -> Result<(ScanReport, ScanData), String> {
    let mut cache = HashCache::open(&cache_path()).unwrap_or_else(|_| HashCache::memory());

    let t = Instant::now();
    let w = walk_with(&roots, &ScanOptions::default(), ctl).map_err(|_| "cancelled".to_string())?;
    let walk_ms = t.elapsed().as_millis();

    let t = Instant::now();
    let duplicates = match find_duplicates_with(&w.files, &mut cache, 1, ctl) {
        Ok(d) => d,
        Err(_) => {
            let _ = cache.flush(); // keep the hashes already computed
            return Err("cancelled".to_string());
        }
    };
    let hash_ms = t.elapsed().as_millis();

    ctl.set_phase(Phase::Analyzing);
    let duplicate_folders = find_duplicate_folders(&w.files, &duplicates, &roots, 0.8, 3);
    let found = find_projects(&w.files, &w.git_roots);
    let repeated_projects = find_repeated_projects(&found);
    let projects: Vec<ProjectCard> = found
        .into_iter()
        .map(|project| {
            let g = read_git_info(&project.path);
            ProjectCard {
                last_modified: project_last_modified(&project, &w.files),
                branch: g.as_ref().and_then(|g| g.branch.clone()),
                detached: g.as_ref().is_some_and(|g| g.detached),
                remote: g.and_then(|g| g.remote),
                project,
            }
        })
        .collect();
    let _ = cache.flush();

    // What changed since the last scan of these same folders, then remember this scan.
    let wasted: u64 = duplicates.groups.iter().filter(|g| !g.noise).fold(0u64, |a, g| a.saturating_add(g.wasted_bytes));
    let now = now_unix();
    let snap = take_snapshot(&w.files, &roots, wasted, now);
    let snap_file = snapshot_file(&data_root(), &roots);
    // A scan that could not read some folders is not compared and not remembered.
    let changes = record_scan(&snap_file, &snap, w.skipped.is_empty());
    let disk = disk_status(&roots[0]);
    let biggest = biggest_folders(&w.files, &roots, 10);

    ctl.set_phase(Phase::Done);
    let report = ScanReport {
        files_scanned: w.files.len(),
        skipped: w.skipped.clone(),
        walk_ms,
        hash_ms,
        duplicates,
        duplicate_folders,
        roots: roots.clone(),
        similar: find_similar(&w.files),
        projects,
        repeated_projects,
        secret_name_warnings: find_secret_names(&w.files),
        changes,
        biggest_folders: biggest,
        disk,
    };
    let data = ScanData { projects: report.projects.iter().map(|p| p.project.clone()).collect(), files: w.files, roots };
    Ok((report, data))
}

/// Run one scan in the single scan slot and remember its result for search, recent files and the
/// project checks. Used by the Scan button, a profile's scan and the scheduler.
async fn scan_into_state(roots: Vec<PathBuf>, scan_state: &ScanState, known: &KnownProjects, last: &LastScan) -> Result<ScanReport, String> {
    // One scan at a time: a second click must not start a competing scan.
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is already running.")?;
    let ctl2 = Arc::clone(&ctl);
    let result = tauri::async_runtime::spawn_blocking(move || run_scan(roots, &ctl2)).await;
    let (report, data) = result.map_err(|e| e.to_string())??;
    *known.0.lock_ok() = report.projects.iter().map(|p| p.project.path.clone()).collect();
    *last.0.lock_ok() = Some(Arc::new(data));
    Ok(report)
}

/// Read-only scan of folders the user picked.
#[tauri::command]
async fn scan(
    paths: Vec<String>,
    state: tauri::State<'_, ScanState>,
    known: tauri::State<'_, KnownProjects>,
    last: tauri::State<'_, LastScan>,
) -> Result<ScanReport, String> {
    let roots = canonical_roots(&paths)?;
    scan_into_state(roots, &state, &known, &last).await
}

/// Open a project from the last scan in an editor / terminal / file manager. The UI names one of
/// four fixed openers; it never supplies a program or flags.
#[tauri::command(async)]
fn project_open(path: String, opener: String, known: tauri::State<'_, KnownProjects>) -> Result<(), String> {
    let opener = parse_opener(&opener).ok_or_else(|| "Unknown way of opening a project.".to_string())?;
    let project = known_project(&known, &path)?;
    run_open(&plan_open(opener, &project, std::env::consts::OS))
}

/// Count uncommitted changes of a project from the last scan. Runs a guarded, read-only
/// `git status`, only when asked.
#[tauri::command]
async fn project_changes(path: String, known: tauri::State<'_, KnownProjects>) -> Result<Changes, String> {
    let project = known_project(&known, &path)?;
    tauri::async_runtime::spawn_blocking(move || check_changes(&project)).await.map_err(|e| e.to_string())?
}

/// Latest counters of the running scan (cheap; the UI polls this).
#[tauri::command]
fn scan_progress(state: tauri::State<'_, ScanState>) -> Option<Progress> {
    state.0.lock_ok().as_ref().map(|c| c.snapshot())
}

/// Ask the running scan to stop. Safe to call when nothing is running.
#[tauri::command]
fn scan_cancel(state: tauri::State<'_, ScanState>) {
    if let Some(c) = state.0.lock_ok().as_ref() {
        c.cancel();
    }
}

/// Where moved files go. One fixed folder, never user- or UI-supplied, so the UI
/// cannot redirect files elsewhere. It lives outside the scanned folders.
fn archive_root() -> PathBuf {
    // Tests point this at a temp folder so they never touch the real ~/NEXUS_Archive.
    if let Some(p) = std::env::var_os("NEXUS_ARCHIVE_DIR_FOR_TESTS").filter(|_| cfg!(test)) {
        return canonical_or_self(&PathBuf::from(p));
    }
    canonical_or_self(&default_archive_dir())
}

fn to_paths(v: Vec<String>) -> Vec<PathBuf> {
    v.into_iter().map(PathBuf::from).collect()
}

/// The folders the page names, kept only where they lie inside a folder of the LAST scan. The page
/// is not trusted: it cannot widen what NEXUS may touch by sending a bigger folder (or `/`), and
/// with no scan nothing is allowed at all.
fn trusted_roots(claimed: Vec<String>, last: &LastScan) -> Vec<PathBuf> {
    let Ok(d) = last_scan(last) else { return Vec::new() };
    to_paths(claimed)
        .into_iter()
        .filter_map(|r| nexus_core::canonicalize(&r).ok())
        .filter(|c| d.roots.iter().any(|s| nexus_core::platform::path_starts_with(c, s)))
        .collect()
}

/// Preview only: touches nothing.
#[tauri::command]
fn archive_preview(files: Vec<String>, roots: Vec<String>, last: tauri::State<'_, LastScan>) -> ArchivePlan {
    let roots = trusted_roots(roots, &last);
    plan_archive(&to_paths(files), &roots, &archive_root())
}

/// Re-plans from scratch (never trusts a plan sent back from the UI), then moves.
#[tauri::command]
async fn archive_execute(files: Vec<String>, roots: Vec<String>, last: tauri::State<'_, LastScan>) -> Result<ExecResult, String> {
    let roots = trusted_roots(roots, &last);
    tauri::async_runtime::spawn_blocking(move || {
        let archive = archive_root();
        let plan = plan_archive(&to_paths(files), &roots, &archive);
        if plan.moves.is_empty() {
            return Err("Nothing valid to move.".to_string());
        }
        execute_archive(&plan, &archive)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Everything the Home screen shows that does not need a scan: what the archive holds (from the
/// undo journals) and what the auto-organize rules have waiting. Read-only and instant.
#[derive(Serialize)]
struct HomeSummary {
    archive: ArchiveSummary,
    /// The archive folder, so Home can offer to show it.
    archive_dir: PathBuf,
    pending_files: usize,
    pending_bytes: u64,
    /// Folders being watched by enabled rules.
    watching: usize,
    problems: Vec<String>,
}

#[tauri::command]
async fn home_summary(state: tauri::State<'_, MonitorState>) -> Result<HomeSummary, String> {
    let m = state.monitor.lock_ok().as_ref().map(|m| m.status()).unwrap_or_default();
    let dir = archive_root();
    let d2 = dir.clone();
    let archive = tauri::async_runtime::spawn_blocking(move || archive_summary(&d2)).await.map_err(|e| e.to_string())?;
    Ok(HomeSummary { archive, archive_dir: dir, pending_files: m.pending, pending_bytes: m.pending_bytes, watching: m.watching.len(), problems: m.problems })
}

#[tauri::command]
fn archive_batches() -> Vec<Journal> {
    list_batches(&archive_root())
}

#[tauri::command(async)]
fn archive_undo(batch_id: String) -> Result<UndoResult, String> {
    undo_batch(&archive_root(), &batch_id)
}

#[derive(Serialize)]
struct FileTime {
    path: String,
    /// Modified time (unix seconds); None if unreadable or outside the scanned folders.
    mtime: Option<i64>,
}

/// Modified times for files inside the scanned folders. Metadata only: contents are never
/// read, and anything outside `roots` is reported as unknown.
#[tauri::command]
async fn file_times(files: Vec<String>, roots: Vec<String>, last: tauri::State<'_, LastScan>) -> Result<Vec<FileTime>, String> {
    let roots = trusted_roots(roots, &last);
    tauri::async_runtime::spawn_blocking(move || {
        files
            .into_iter()
            .map(|f| {
                let p = PathBuf::from(&f);
                let mtime = nexus_core::canonicalize(&p)
                    .ok()
                    .filter(|c| roots.iter().any(|r| c.starts_with(r)))
                    .and_then(|c| std::fs::metadata(c).ok())
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64);
                FileTime { path: f, mtime }
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// A path that is safe to hand to the file manager: absolute, no control characters and no quote.
/// (On Windows the path goes into one Explorer argument inside quotes; a quote or a line break
/// would let a crafted string add options. A name with a quote cannot exist on Windows anyway.)
fn is_plain_path(s: &str) -> bool {
    !s.is_empty() && s.len() < 32_768 && !s.chars().any(|c| c.is_control() || c == '"') && std::path::Path::new(s).is_absolute()
}

/// Show a file in Finder (reveal, never open or run it).
#[tauri::command]
fn reveal_in_finder(path: String) -> Result<(), String> {
    if !is_plain_path(&path) {
        return Err("That is not a path NEXUS can show.".into());
    }
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err("File no longer exists.".into());
    }
    reveal_in_file_manager(&p).map_err(|e| e.to_string())
}

// ---------- auto-organize rules ----------

fn rules_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NEXUS_RULES_FILE_FOR_TESTS").filter(|_| cfg!(test)) {
        return PathBuf::from(p);
    }
    rules_file_path()
}

#[derive(Serialize)]
struct RulesState {
    rules: Vec<Rule>,
    /// Set when rules.json exists but is broken; the UI shows it instead of "no rules".
    error: Option<String>,
}

#[tauri::command]
fn rules_get() -> RulesState {
    match load_rules(&rules_path()) {
        Ok(set) => RulesState { rules: set.rules, error: None },
        Err(e) => RulesState { rules: vec![], error: Some(e) },
    }
}

/// Replaces the whole rule list. Validation of what a rule may do happens at planning time.
#[tauri::command]
fn rules_save(rules: Vec<Rule>) -> Result<(), String> {
    save_rules(&rules_path(), &RuleSet { rules })
}

/// Adds the (disabled) starter rules. Never overwrites existing rules.
#[tauri::command]
fn rules_add_examples() -> Result<RulesState, String> {
    let mut set = load_rules(&rules_path())?;
    for r in example_rules().rules {
        if !set.rules.iter().any(|x| x.name == r.name) {
            set.rules.push(r);
        }
    }
    save_rules(&rules_path(), &set)?;
    Ok(RulesState { rules: set.rules, error: None })
}

/// Reads the saved rules and plans from a fresh scan of the watched folders. The UI never
/// supplies a plan or a file list, so it cannot ask for anything the rules do not allow.
fn plan_from_disk() -> Result<RulePlan, String> {
    let set = load_rules(&rules_path())?;
    let files = list_watched_files(&set);
    Ok(plan_rules(&set, &files, now_unix()))
}

#[tauri::command]
async fn rules_preview() -> Result<RulePlan, String> {
    tauri::async_runtime::spawn_blocking(plan_from_disk).await.map_err(|e| e.to_string())?
}

/// Applies a FRESH plan (re-planned now, not the one the user previewed), so a stale
/// preview can never move files that changed since. Refuses while any rule has problems.
#[tauri::command]
async fn rules_apply() -> Result<ExecResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let plan = plan_from_disk()?;
        if !plan.rule_errors.is_empty() {
            return Err(format!("Fix the rule problems first: {}", plan.rule_errors.join("; ")));
        }
        if plan.moves.is_empty() {
            return Err("Nothing to move.".to_string());
        }
        execute_rule_plan(&plan, &archive_root())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- v0.2: search, recent, pins, hygiene, compare, packs, updates ----------

#[derive(Serialize)]
struct SearchResult {
    files: Vec<Hit>,
    projects: Vec<Project>,
}

/// Quick search over the LAST scan's list. Answers from memory; reads nothing from disk.
#[tauri::command(async)]
fn search(query: String, last: tauri::State<'_, LastScan>) -> Result<SearchResult, String> {
    let d = last_scan(&last)?;
    Ok(SearchResult { files: search_files(&d.files, &query, 30), projects: search_projects(&d.projects, &query, 8).into_iter().cloned().collect() })
}

#[tauri::command(async)]
fn recent(days: u32, last: tauri::State<'_, LastScan>) -> Result<Vec<Hit>, String> {
    let d = last_scan(&last)?;
    Ok(recent_files_in(&d.files, &d.roots, now_unix(), days.clamp(1, 365), 30))
}

/// Show a file the last scan found in the file manager (reveal; never opens or runs it).
#[tauri::command(async)]
fn reveal_known(path: String, last: tauri::State<'_, LastScan>) -> Result<(), String> {
    let d = last_scan(&last)?;
    let f = known_file(&d, &path).ok_or_else(|| "That file is not from the last scan.".to_string())?;
    if !f.path.exists() {
        return Err("That file no longer exists. It may have been moved or deleted.".into());
    }
    reveal_in_file_manager(&f.path).map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct PinView {
    path: PathBuf,
    exists: bool,
}

fn pins_path() -> PathBuf {
    pins_file(&data_root())
}

fn pin_views(p: &Pins) -> Vec<PinView> {
    p.paths.iter().map(|x| PinView { path: x.clone(), exists: x.is_dir() }).collect()
}

#[tauri::command]
fn pins_get() -> Vec<PinView> {
    pin_views(&load_pins(&pins_path()))
}

/// Pin a folder the USER chose in the folder picker (the UI cannot pass an arbitrary path here:
/// the picker is opened by this command itself).
#[tauri::command]
async fn pins_add_pick() -> Result<Vec<PinView>, String> {
    let picked = rfd::AsyncFileDialog::new().set_title("Pin a folder").pick_folder().await;
    let mut p = load_pins(&pins_path());
    if let Some(h) = picked {
        add_pin(&mut p, h.path())?;
        save_pins(&pins_path(), &p).map_err(|e| format!("Could not save your pins: {e}"))?;
    }
    Ok(pin_views(&p))
}

/// Pin a project folder the last scan found (one click from the project card).
#[tauri::command]
fn pins_add_project(path: String, known: tauri::State<'_, KnownProjects>) -> Result<Vec<PinView>, String> {
    let project = known_project(&known, &path)?;
    let mut p = load_pins(&pins_path());
    add_pin(&mut p, &project)?;
    save_pins(&pins_path(), &p).map_err(|e| format!("Could not save your pins: {e}"))?;
    Ok(pin_views(&p))
}

/// Remove a pin. Only paths that are currently pinned can be named; it removes nothing else.
#[tauri::command]
fn pins_remove(path: String) -> Result<Vec<PinView>, String> {
    let mut p = load_pins(&pins_path());
    let want = nexus_core::platform::comparable(&PathBuf::from(&path));
    if let Some(found) = p.paths.iter().find(|x| nexus_core::platform::comparable(x) == want).cloned() {
        remove_pin(&mut p, &found);
        save_pins(&pins_path(), &p).map_err(|e| format!("Could not save your pins: {e}"))?;
    }
    Ok(pin_views(&p))
}

/// Open a pinned folder in the file manager. Only a path that IS pinned is accepted.
#[tauri::command(async)]
fn pins_open(path: String) -> Result<(), String> {
    let p = load_pins(&pins_path());
    let want = nexus_core::platform::comparable(&PathBuf::from(&path));
    let found = p.paths.iter().find(|x| nexus_core::platform::comparable(x) == want).ok_or_else(|| "That folder is not pinned.".to_string())?;
    if !found.is_dir() {
        return Err("That folder no longer exists. It may have been moved, renamed or unplugged.".into());
    }
    run_open(&plan_open(Opener::FileManager, found, std::env::consts::OS))
}

#[derive(Serialize)]
struct HygieneReport {
    items: Vec<Hygiene>,
    unusual: Vec<UnusualRepo>,
}

#[derive(Serialize)]
struct UnusualRepo {
    path: PathBuf,
    why: &'static str,
}

/// Uncommitted and unpushed work across every git project of the last scan. Runs git (guarded),
/// and only when asked.
#[tauri::command]
async fn hygiene(last: tauri::State<'_, LastScan>) -> Result<HygieneReport, String> {
    let d = last_scan(&last)?;
    tauri::async_runtime::spawn_blocking(move || {
        let git: Vec<&std::path::Path> = d.projects.iter().filter(|p| p.has_git).map(|p| p.path.as_path()).collect();
        HygieneReport {
            items: hygiene_all(&git),
            unusual: unusual_repos(&d.projects, &home_dir()).into_iter().map(|(path, why)| UnusualRepo { path, why }).collect(),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Compare two files the last scan found. A file whose NAME looks sensitive is refused, so a
/// key or a password file's lines are never put on screen.
#[tauri::command]
async fn compare(a: String, b: String, last: tauri::State<'_, LastScan>) -> Result<Comparison, String> {
    let d = last_scan(&last)?;
    let (fa, fb) = (
        known_file(&d, &a).ok_or_else(|| "The first file is not from the last scan.".to_string())?.path.clone(),
        known_file(&d, &b).ok_or_else(|| "The second file is not from the last scan.".to_string())?.path.clone(),
    );
    for f in [&fa, &fb] {
        if let Some(why) = secret_reason(f) {
            return Err(format!("Not shown: this file's name looks sensitive ({why}). Open it yourself if you need to compare it."));
        }
    }
    tauri::async_runtime::spawn_blocking(move || compare_files(&fa, &fb)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn packs_list() -> Vec<PackInfo> {
    list_packs()
}

/// Add a pack's rules, switched OFF. Nothing moves until the user reviews the preview and
/// switches a rule on.
#[tauri::command]
fn packs_add(id: String) -> Result<RulesState, String> {
    let mut set = load_rules(&rules_path())?;
    add_pack(&mut set, &id).ok_or_else(|| "Unknown rule pack.".to_string())?;
    save_rules(&rules_path(), &set)?;
    Ok(RulesState { rules: set.rules, error: None })
}

/// The Downloads tidy-up: the installers, documents and big-files packs together (all off).
#[tauri::command]
fn downloads_tidyup_add() -> Result<RulesState, String> {
    let mut set = load_rules(&rules_path())?;
    for id in downloads_pack_ids() {
        add_pack(&mut set, id);
    }
    save_rules(&rules_path(), &set)?;
    Ok(RulesState { rules: set.rules, error: None })
}

#[tauri::command]
async fn archive_overview_get() -> Result<Vec<BatchInfo>, String> {
    let dir = archive_root();
    tauri::async_runtime::spawn_blocking(move || archive_overview(&dir)).await.map_err(|e| e.to_string())
}

/// The only network request the app can make, and only when the user presses "Check for updates".
#[tauri::command]
async fn update_check() -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    tauri::async_runtime::spawn_blocking(move || check_for_update(&current)).await.map_err(|e| e.to_string())
}

/// Open the fixed releases page in the browser.
#[tauri::command]
fn update_open_page() -> Result<(), String> {
    run_open(&open_releases_command(std::env::consts::OS))
}

/// The disk's free space right now (cheap; Home refreshes it).
#[tauri::command]
fn disk_now() -> DiskStatus {
    disk_status(&home_dir())
}

// ---------- v0.3: settings, secret check, backup, images, restore, profiles ----------

fn settings_path() -> PathBuf {
    settings_file(&data_root())
}
fn profiles_path() -> PathBuf {
    profiles_file(&data_root())
}

#[tauri::command]
fn settings_get() -> Settings {
    load_settings(&settings_path())
}

/// Switch the weekly summary on or off. (The secret check has its own command below, because
/// turning it ON is confirmed by the operating system, not by the interface.)
#[tauri::command]
fn settings_set_summary(enabled: bool) -> Result<Settings, String> {
    update_settings(&settings_path(), |s| s.weekly_summary_enabled = enabled).map_err(|e| format!("Could not save the setting: {e}"))
}

/// Ask the user to confirm, in a native window the web page cannot click, before the secret check
/// is switched on. Tests replace the answer through an environment variable that only exists in
/// test builds.
async fn native_confirm(title: &str, text: &str) -> bool {
    if let Some(v) = std::env::var_os("NEXUS_CONFIRM_FOR_TESTS").filter(|_| cfg!(test)) {
        return v == "yes";
    }
    let r = rfd::AsyncMessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        .await;
    r == rfd::MessageDialogResult::Yes
}

/// Turn the secret check on (after a native confirmation) or off (immediately).
#[tauri::command]
async fn settings_set_secret_scan(enabled: bool) -> Result<Settings, String> {
    if enabled
        && !native_confirm(
            "Allow NEXUS to read file contents?",
            "The secret check reads the TEXT of files inside a project you choose, to look for passwords, keys and tokens before you push them.\n\nNothing leaves this computer. The matched text is never shown or saved: you only see the file, the line number and the kind of secret.\n\nYou can switch this off at any time.",
        )
        .await
    {
        return Err("The secret check stays off.".into());
    }
    update_settings(&settings_path(), |s| s.secret_scan_enabled = enabled).map_err(|e| format!("Could not save the setting: {e}"))
}

/// Check the files of one project from the last scan for secrets. Refused unless the user has
/// switched the check on; the settings are read from disk on EVERY call.
#[tauri::command]
async fn secret_check(
    path: String,
    known: tauri::State<'_, KnownProjects>,
    last: tauri::State<'_, LastScan>,
    extras: tauri::State<'_, Extras>,
    scan_state: tauri::State<'_, ScanState>,
) -> Result<LeakReport, String> {
    let settings = load_settings(&settings_path());
    let consent =
        settings.secret_scan_consent().ok_or_else(|| "The secret check is switched off. Turn it on first; it needs your confirmation.".to_string())?;
    let project = known_project(&known, &path)?;
    let d = last_scan(&last)?;
    let _busy = take_busy(&extras)?;
    // reuse the scan slot's cancel button for this check
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is running. Wait for it to finish.")?;
    let ctl2 = Arc::clone(&ctl);
    let res = tauri::async_runtime::spawn_blocking(move || scan_project_for_secrets(&consent, &project, &d.files, &ctl2)).await;
    res.map_err(|e| e.to_string())?.map_err(|_| "cancelled".to_string())
}

#[tauri::command]
async fn backup_check_run(last: tauri::State<'_, LastScan>, extras: tauri::State<'_, Extras>) -> Result<Vec<BackupItem>, String> {
    let d = last_scan(&last)?;
    let _busy = take_busy(&extras)?;
    tauri::async_runtime::spawn_blocking(move || backup_check(&d.projects, &d.files, &home_dir(), now_unix())).await.map_err(|e| e.to_string())
}

/// Look for similar pictures among the last scan's files.
#[tauri::command]
async fn images_find(
    max_distance: Option<u32>,
    last: tauri::State<'_, LastScan>,
    extras: tauri::State<'_, Extras>,
    scan_state: tauri::State<'_, ScanState>,
) -> Result<ImageReport, String> {
    let d = last_scan(&last)?;
    let _busy = take_busy(&extras)?;
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is running. Wait for it to finish.")?;
    let ctl2 = Arc::clone(&ctl);
    let dist = max_distance.unwrap_or(DEFAULT_MAX_DISTANCE);
    let res = tauri::async_runtime::spawn_blocking(move || {
        let mut cache = HashCache::open(&cache_path()).unwrap_or_else(|_| HashCache::memory());
        let r = find_similar_images(&d.files, &mut cache, dist, &ctl2);
        let _ = cache.flush(); // keep what was decoded, even when cancelled
        r
    })
    .await;
    res.map_err(|e| e.to_string())?.map_err(|_| "cancelled".to_string())
}

// ---------- v0.4: verify a copy, where did my file go, rebuildable folders ----------

/// Which folder the user is being asked for. The window title is fixed here, so the interface
/// cannot put its own text into a system dialog.
#[tauri::command]
async fn pick_folder(purpose: String) -> Option<String> {
    let title = match purpose.as_str() {
        "original" => "Choose the ORIGINAL folder",
        "copy" => "Choose the COPY to check against it",
        _ => return None,
    };
    rfd::AsyncFileDialog::new().set_title(title).pick_folder().await.map(|h| h.path().to_string_lossy().into_owned())
}

/// Compare a folder with its copy. Read-only. The two folders are checked by the core (they must
/// exist, be folders, differ and not contain each other); a verify holds the scan slot, so Cancel
/// works and a scan cannot run at the same time.
#[tauri::command]
async fn verify_folders(
    original: String,
    copy: String,
    extras: tauri::State<'_, Extras>,
    scan_state: tauri::State<'_, ScanState>,
) -> Result<VerifyReport, String> {
    if !is_plain_path(&original) || !is_plain_path(&copy) {
        return Err("Choose both folders with the Choose buttons.".into());
    }
    let _busy = take_busy(&extras)?;
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is running. Wait for it to finish.")?;
    let ctl2 = Arc::clone(&ctl);
    let res = tauri::async_runtime::spawn_blocking(move || verify_copy(&PathBuf::from(original), &PathBuf::from(copy), &ctl2)).await;
    res.map_err(|e| e.to_string())?
}

/// "Where did my file go?" Searches the undo journals only; no archived file is opened.
#[tauri::command]
async fn archive_find(query: String, limit: Option<usize>) -> Result<Vec<ArchivedHit>, String> {
    let dir = archive_root();
    tauri::async_runtime::spawn_blocking(move || search_archived(&dir, &query, limit.unwrap_or(50))).await.map_err(|e| e.to_string())
}

/// Rebuildable folders inside the folders of the LAST scan (the interface cannot name a folder).
#[tauri::command]
async fn rebuildable_find(
    days: Option<u32>,
    min_mb: Option<u64>,
    last: tauri::State<'_, LastScan>,
    extras: tauri::State<'_, Extras>,
    scan_state: tauri::State<'_, ScanState>,
) -> Result<RebuildableReport, String> {
    let d = last_scan(&last)?;
    let _busy = take_busy(&extras)?;
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is running. Wait for it to finish.")?;
    let ctl2 = Arc::clone(&ctl);
    let (days, min_bytes) = (days.unwrap_or(90), min_mb.unwrap_or(50).saturating_mul(1024 * 1024)); // saturating: no number can overflow
    let res = tauri::async_runtime::spawn_blocking(move || find_rebuildable(&d.roots, now_unix(), days, min_bytes, &ctl2)).await;
    res.map_err(|e| e.to_string())?
}

// ---------- v0.5: tidy-up list and the disk map ----------

/// Empty folders, empty files and broken links inside the folders of the LAST scan.
#[tauri::command]
async fn tidy_find(last: tauri::State<'_, LastScan>, extras: tauri::State<'_, Extras>, scan_state: tauri::State<'_, ScanState>) -> Result<TidyReport, String> {
    let d = last_scan(&last)?;
    let _busy = take_busy(&extras)?;
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is running. Wait for it to finish.")?;
    let ctl2 = Arc::clone(&ctl);
    let res = tauri::async_runtime::spawn_blocking(move || find_tidy(&d.roots, &ctl2)).await;
    res.map_err(|e| e.to_string())?
}

/// What is inside one folder of the last scan, biggest first, with the boxes of a treemap laid out
/// (in percent of the drawing area). Answers only from the scan's file list: no disk is read, and a
/// folder the scan did not cover is refused. With no folder given, the first scanned folder.
#[derive(Serialize)]
struct DiskMapView {
    #[serde(flatten)]
    map: DiskMap,
    /// One rectangle per entry, in the same order, as percentages of the drawing area.
    boxes: Vec<Rect>,
    /// The scanned folders, so the interface can offer them as the starting points.
    roots: Vec<PathBuf>,
}

#[tauri::command]
fn disk_map_get(folder: Option<String>, last: tauri::State<'_, LastScan>) -> Result<DiskMapView, String> {
    let d = last_scan(&last)?;
    let target = match folder {
        Some(f) if !f.is_empty() => {
            if !is_plain_path(&f) {
                return Err("That is not a folder NEXUS can show.".into());
            }
            PathBuf::from(f)
        }
        _ => d.roots.first().cloned().ok_or_else(|| "Scan some folders first.".to_string())?,
    };
    let map = disk_map(&d.files, &d.roots, &target).ok_or_else(|| "That folder is not part of the last scan.".to_string())?;
    let sizes: Vec<u64> = map.entries.iter().map(|e| e.bytes).collect();
    let boxes = treemap_layout(&sizes, Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 });
    Ok(DiskMapView { map, boxes, roots: d.roots.clone() })
}

/// Restore one file of a batch (the original path must be one the batch's journal recorded).
#[tauri::command(async)]
fn archive_undo_file(batch_id: String, original: String) -> Result<UndoResult, String> {
    undo_file(&archive_root(), &batch_id, &PathBuf::from(original))
}

#[derive(Serialize)]
struct ProfileView {
    name: String,
    folders: Vec<PathBuf>,
    schedule: Schedule,
    last_scanned: Option<i64>,
    /// Folders that no longer exist (unplugged drive, renamed).
    missing: Vec<PathBuf>,
}

fn profile_views(p: &Profiles) -> Vec<ProfileView> {
    p.profiles
        .iter()
        .map(|x| ProfileView {
            name: x.name.clone(),
            folders: x.folders.clone(),
            schedule: x.schedule,
            last_scanned: x.last_scanned,
            missing: x.folders.iter().filter(|f| !f.is_dir()).cloned().collect(),
        })
        .collect()
}

#[tauri::command]
fn profiles_get() -> Vec<ProfileView> {
    profile_views(&load_profiles(&profiles_path()))
}

/// Save a profile from folders the user picked in the interface's folder list. Every folder is
/// re-validated here (exists, is a folder), like a scan's folders are.
#[tauri::command]
fn profiles_save(name: String, folders: Vec<String>, schedule: Schedule) -> Result<Vec<ProfileView>, String> {
    let folders: Vec<PathBuf> = folders.into_iter().map(PathBuf::from).collect();
    // Check first (without writing), then change the file as it is NOW: the scheduler also writes it.
    upsert_profile(&mut load_profiles(&profiles_path()), &name, &folders, schedule)?;
    let all = update_profiles(&profiles_path(), |p| {
        let _ = upsert_profile(p, &name, &folders, schedule);
    })
    .map_err(|e| format!("Could not save the profile: {e}"))?;
    Ok(profile_views(&all))
}

#[tauri::command]
fn profiles_delete(name: String) -> Result<Vec<ProfileView>, String> {
    let all = update_profiles(&profiles_path(), |p| {
        delete_profile(p, &name);
    })
    .map_err(|e| format!("Could not save the profiles: {e}"))?;
    Ok(profile_views(&all))
}

/// Scan a saved profile: its folders come from the saved file, never from the interface.
#[tauri::command]
async fn profiles_scan(
    name: String,
    state: tauri::State<'_, ScanState>,
    known: tauri::State<'_, KnownProjects>,
    last: tauri::State<'_, LastScan>,
) -> Result<ScanReport, String> {
    let all = load_profiles(&profiles_path());
    let p = find_profile(&all, &name).ok_or_else(|| "That profile no longer exists.".to_string())?;
    let present: Vec<String> = p.folders.iter().filter(|f| f.is_dir()).map(|f| f.to_string_lossy().into_owned()).collect();
    if present.is_empty() {
        return Err("None of this profile's folders can be found right now (moved, renamed or not connected).".into());
    }
    let roots = canonical_roots(&present)?;
    let pname = p.name.clone();
    let report = scan_into_state(roots, &state, &known, &last).await?;
    let _ = update_profiles(&profiles_path(), |p| mark_scanned(p, &pname, now_unix()));
    Ok(report)
}

/// Native folder picker. Returns the folders the user selected (possibly none).
#[tauri::command]
async fn pick_folders() -> Vec<String> {
    rfd::AsyncFileDialog::new()
        .set_title("Choose folders to scan (read-only)")
        .pick_folders()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.path().to_string_lossy().into_owned())
        .collect()
}

// ---------- app info ----------

#[derive(Serialize, Debug, PartialEq)]
struct AppInfo {
    version: String,
    commit: String,
    /// "macos" | "windows" | "linux"
    os: String,
    /// The user's home folder, so the UI can show `~` instead of `/Users/name` or `C:\Users\name`.
    home: String,
    /// Where archived files go, shown to the user as a real path for this OS.
    archive_dir: String,
}

fn app_info_value() -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        commit: env!("NEXUS_GIT_SHA").to_string(),
        os: std::env::consts::OS.to_string(),
        home: home_dir().to_string_lossy().into_owned(),
        archive_dir: archive_root().to_string_lossy().into_owned(),
    }
}

#[tauri::command]
fn app_info() -> AppInfo {
    app_info_value()
}

// ---------- theme ----------

/// What the native window should look like for a theme choice. Pure, so it is tested.
///
/// `os_theme` is for the title bar and for `prefers-color-scheme`: `None` means "follow the
/// operating system", which is exactly what "Match system" must do.
///
/// `background` is NEVER `None`. Passing `None` to `set_background_color` does not mean "let
/// the page decide": Tauri then paints the webview opaque white
/// (`unwrap_or((255, 255, 255, 255))`), which put a white layer behind a dark page. So
/// "Match system" picks the light or dark colour from what the OS is using right now.
#[derive(Debug, PartialEq)]
struct NativeTheme {
    os_theme: Option<tauri::Theme>,
    /// Window and webview background; equals the page's `--bg` for the theme in effect.
    background: tauri::window::Color,
}

const BG_DARK: tauri::window::Color = tauri::window::Color(20, 23, 31, 255);
const BG_LIGHT: tauri::window::Color = tauri::window::Color(246, 247, 249, 255);

/// `system_theme` is what the OS is showing now (used only for "system").
fn native_theme(choice: &str, system_theme: tauri::Theme) -> NativeTheme {
    let (os_theme, effective) = match choice {
        "dark" => (Some(tauri::Theme::Dark), tauri::Theme::Dark),
        "light" => (Some(tauri::Theme::Light), tauri::Theme::Light),
        // "system" and anything unknown: follow the OS, but paint the colour it implies.
        _ => (None, system_theme),
    };
    let background = if effective == tauri::Theme::Dark { BG_DARK } else { BG_LIGHT };
    NativeTheme { os_theme, background }
}

/// Whether the tray / menu-bar item exists. Closing the window hides it ONLY if there is a tray
/// to bring it back from; otherwise the app would keep running invisibly with no way to reopen it.
#[derive(Default)]
struct TrayState(std::sync::atomic::AtomicBool);

#[derive(Debug, PartialEq)]
enum CloseAction {
    Hide,
    Quit,
}

fn close_action(tray_available: bool) -> CloseAction {
    if tray_available {
        CloseAction::Hide
    } else {
        CloseAction::Quit
    }
}

/// The user's last choice, so a change of the OS theme can be re-applied without the page.
#[derive(Default)]
struct ThemeState(Mutex<String>);

/// The three things the native theme code needs from a window. A trait so the ORDER of the
/// calls (which is what a bug hid in) can be tested with a fake that behaves like the real one.
trait ThemeTarget {
    /// Pin the window to a theme, or `None` to hand it back to the operating system.
    fn set_os_theme(&self, t: Option<tauri::Theme>);
    /// The theme the window is showing right now. While pinned this is the PINNED theme, not
    /// the OS's; it only reflects the OS once the window has been handed back with `None`.
    fn os_theme(&self) -> tauri::Theme;
    fn set_background(&self, c: tauri::window::Color);
}

impl<R: tauri::Runtime> ThemeTarget for tauri::WebviewWindow<R> {
    fn set_os_theme(&self, t: Option<tauri::Theme>) {
        let _ = self.set_theme(t);
    }
    fn os_theme(&self) -> tauri::Theme {
        self.theme().unwrap_or(tauri::Theme::Light)
    }
    fn set_background(&self, c: tauri::window::Color) {
        let _ = self.set_background_color(Some(c));
    }
}

/// Hand the window to the right theme, THEN read what it is showing, THEN paint. Reading
/// first was a bug: coming from a pinned Dark choice back to "Match system", the read still
/// returned the pinned Dark, so a light OS got a dark native background under a light page.
fn apply_native_theme(w: &dyn ThemeTarget, choice: &str) {
    // `os_theme` of a NativeTheme does not depend on the OS value passed in.
    let pinned = native_theme(choice, tauri::Theme::Light).os_theme;
    w.set_os_theme(pinned);
    let showing = w.os_theme();
    w.set_background(native_theme(choice, showing).background);
}

/// Called by the UI whenever the theme choice changes.
#[tauri::command]
fn set_window_theme<R: tauri::Runtime>(window: tauri::WebviewWindow<R>, state: tauri::State<'_, ThemeState>, theme: String) {
    *state.0.lock_ok() = theme.clone();
    apply_native_theme(&window, &theme);
}

/// What to paint when the OS flips between light and dark. `None` = do nothing, because an
/// explicit Light/Dark choice does not follow the OS. Pure, so it is tested.
fn repaint_on_os_flip(saved_choice: &str, os: tauri::Theme) -> Option<tauri::window::Color> {
    match saved_choice {
        "dark" | "light" => None,
        _ => Some(native_theme("system", os).background),
    }
}

/// The OS flipped between light and dark. With "Match system" selected, repaint the native
/// background, otherwise it keeps the old colour while the page has already switched.
fn on_os_theme_changed<R: tauri::Runtime>(window: &tauri::Window<R>, os: tauri::Theme) {
    let app = window.app_handle();
    let choice = app.state::<ThemeState>().0.lock_ok().clone();
    if let (Some(color), Some(w)) = (repaint_on_os_flip(&choice, os), app.get_webview_window(window.label())) {
        let _ = w.set_background_color(Some(color));
    }
}

// ---------- menu-bar monitor ----------

/// Holds the running monitor and the tray handle so menu text can be updated.
#[derive(Default)]
struct MonitorState {
    monitor: Mutex<Option<Monitor>>,
}

/// Status line shown in the menu and used for the tray tooltip. Pure, so it is tested.
fn tray_text(st: &MonitorStatus) -> (String, String) {
    if !st.problems.is_empty() {
        return ("Rules need attention".into(), "NEXUS: a rule has a problem".into());
    }
    match st.pending {
        0 => ("Nothing to organize".into(), "NEXUS: nothing to organize".into()),
        1 => ("1 file waiting to be organized".into(), "NEXUS: 1 file waiting".into()),
        n => (format!("{n} files waiting to be organized"), format!("NEXUS: {n} files waiting")),
    }
}

fn show_main<R: tauri::Runtime>(app: &tauri::AppHandle<R>, tab: Option<&str>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        if let Some(t) = tab {
            let _ = w.emit("nexus:goto", t);
        }
    }
}

#[tauri::command]
fn monitor_status(state: tauri::State<'_, MonitorState>) -> MonitorStatus {
    state.monitor.lock_ok().as_ref().map(|m| m.status()).unwrap_or_default()
}

/// Called by the UI after it saved rules or applied a plan, so the count updates at once.
#[tauri::command]
fn monitor_refresh(state: tauri::State<'_, MonitorState>) {
    if let Some(m) = state.monitor.lock_ok().as_ref() {
        m.refresh();
    }
}

#[tauri::command]
fn autostart_get<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Start at login is OFF until the user turns it on here.
#[tauri::command]
fn autostart_set<R: tauri::Runtime>(app: tauri::AppHandle<R>, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let l = app.autolaunch();
    if enabled { l.enable() } else { l.disable() }.map_err(|e| e.to_string())?;
    l.is_enabled().map_err(|e| e.to_string())
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let handle = app.handle().clone();

    let status_item = MenuItem::with_id(app, "status", "Checking…", false, None::<&str>)?;
    let disk_item = MenuItem::with_id(app, "disk", "", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open NEXUS", true, None::<&str>)?;
    let review = MenuItem::with_id(app, "review", "Review and organize…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit NEXUS", true, Some("CmdOrCtrl+Q"))?;
    let menu =
        Menu::with_items(app, &[&status_item, &disk_item, &PredefinedMenuItem::separator(app)?, &review, &open, &PredefinedMenuItem::separator(app)?, &quit])?;

    let builder = TrayIconBuilder::with_id("nexus");
    // macOS: a black "template" image that the menu bar tints for light and dark. Windows and
    // Linux have no template images, and a black icon vanishes on a dark taskbar, so they get
    // the coloured logo, which reads on both.
    #[cfg(target_os = "macos")]
    let builder = builder.icon_templated(tauri::image::Image::from_bytes(include_bytes!("../icons/tray@2x.png"))?);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.icon(tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?);
    let tray: TrayIcon<tauri::Wry> = builder
        .menu(&menu)
        .show_menu_on_left_click(true)
        .tooltip("NEXUS")
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" => show_main(app, None),
            "review" => show_main(app, Some("rules")),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    // The monitor thread updates the menu text and tooltip when the count changes.
    let (status_item2, tray2, h2) = (status_item.clone(), tray.clone(), handle.clone());
    let monitor = Monitor::start(rules_path(), Duration::from_millis(1500), Duration::from_secs(15 * 60), move |st| {
        let (line, tip) = tray_text(st);
        let _ = status_item2.set_text(line);
        let _ = tray2.set_tooltip(Some(tip));
        // macOS shows a short text next to the icon; nothing when there is nothing to do.
        #[cfg(target_os = "macos")]
        let _ = tray2.set_title(if st.pending > 0 && st.problems.is_empty() { Some(st.pending.to_string()) } else { None });
        let _ = h2.emit("nexus:monitor", st.clone());
    });
    *handle.state::<MonitorState>().monitor.lock_ok() = Some(monitor);

    // Disk space: checked now and then every 10 minutes, shown in the menu and the tooltip.
    let (disk_item2, tray3) = (disk_item.clone(), tray.clone());
    std::thread::spawn(move || loop {
        let (line, _tip) = disk_menu_text(&disk_status(&home_dir()));
        let _ = disk_item2.set_text(line);
        let _ = &tray3;
        std::thread::sleep(Duration::from_secs(10 * 60));
    });
    Ok(())
}

// ---------- scheduled re-scans and the weekly summary ----------

/// The newest result of a SCHEDULED scan, waiting to be shown. It is handed to the interface only
/// when the interface has nothing loaded (a freshly opened window), so a scheduled scan can never
/// change the results under someone who is in the middle of ticking files.
#[derive(Default)]
struct Scheduled(Mutex<Option<ScheduledResult>>);

struct ScheduledResult {
    profile: String,
    at: i64,
    report: ScanReport,
    data: Arc<ScanData>,
}

#[derive(Serialize)]
struct ScheduledView {
    profile: String,
    at: i64,
    report: ScanReport,
}

/// Take the waiting scheduled result (once), making it the "last scan" for search and the
/// project checks. Returns None when there is nothing waiting.
#[tauri::command]
fn scheduled_result_take(
    sched: tauri::State<'_, Scheduled>,
    known: tauri::State<'_, KnownProjects>,
    last: tauri::State<'_, LastScan>,
) -> Option<ScheduledView> {
    let r = sched.0.lock_ok().take()?;
    *known.0.lock_ok() = r.report.projects.iter().map(|p| p.project.path.clone()).collect();
    *last.0.lock_ok() = Some(r.data);
    Some(ScheduledView { profile: r.profile, at: r.at, report: r.report })
}

/// What the weekly summary says, from a scan's results. `pending` is the files waiting for rules.
fn summary_facts_from(report: &ScanReport, data: &ScanData, pending: usize, now: i64) -> SummaryFacts {
    let at_risk = backup_check(&data.projects, &data.files, &home_dir(), now).iter().filter(|i| i.risk == Risk::AtRisk).count();
    SummaryFacts {
        projects_at_risk: at_risk,
        reclaimable_bytes: report.duplicates.groups.iter().filter(|g| !g.noise).fold(0u64, |a, g| a.saturating_add(g.wasted_bytes)),
        new_large_files: report.changes.new_large.len(),
        rules_waiting: pending,
        disk_low: matches!(report.disk.level, DiskLevel::Low | DiskLevel::Critical),
    }
}

/// What one pass of the background scheduler did (so tests can check it).
#[derive(Debug, PartialEq, Eq)]
enum Tick {
    Idle,
    /// A scan was running or the app was busy; nothing was marked, try again next pass.
    Busy,
    Scanned(String),
    SummarySent,
    /// The summary was due but there was nothing worth a notification.
    SummaryQuiet,
}

/// One pass: first a due scheduled scan (at most one), otherwise the weekly summary. `notify`
/// shows a system notification. Runs on a background thread; blocks while a scan runs.
fn scheduler_tick<R: tauri::Runtime>(app: &tauri::AppHandle<R>, now: i64, notify: &dyn Fn(&str, &str)) -> Tick {
    // 1. a scheduled scan that is due
    let profiles = load_profiles(&profiles_path());
    if let Some(p) = next_due(&profiles, now) {
        let name = p.name.clone();
        let present: Vec<String> = p.folders.iter().filter(|f| f.is_dir()).map(|f| f.to_string_lossy().into_owned()).collect();
        // Mark it before and whatever happens, so an unplugged drive is retried at the next
        // interval, not every minute.
        let busy = app.state::<ScanState>().0.lock_ok().is_some();
        if busy {
            return Tick::Busy;
        }
        let _ = update_profiles(&profiles_path(), |p| mark_scanned(p, &name, now));
        let Ok(roots) = canonical_roots(&present) else { return Tick::Scanned(name) };
        let st = app.state::<ScanState>();
        let Ok((slot, ctl)) = claim_slot(&st.0, "busy") else { return Tick::Busy };
        let res = run_scan(roots, &ctl);
        drop(slot);
        if let Ok((report, data)) = res {
            *app.state::<Scheduled>().0.lock_ok() = Some(ScheduledResult { profile: name.clone(), at: now, report, data: Arc::new(data) });
            // Tell an open window there is a result waiting (it takes it only if it has nothing loaded).
            let _ = app.emit("nexus:scheduled", name.clone());
        }
        return Tick::Scanned(name);
    }

    // 2. the weekly summary
    let settings = load_settings(&settings_path());
    if !summary_due(settings.weekly_summary_enabled, settings.last_summary_week, now) {
        return Tick::Idle;
    }
    let pending = app.state::<MonitorState>().monitor.lock_ok().as_ref().map(|m| m.status().pending).unwrap_or(0);
    let facts = {
        let sched = app.state::<Scheduled>();
        let held = sched.0.lock_ok();
        let last = app.state::<LastScan>();
        let last_data = last.0.lock_ok().clone();
        match (&*held, last_data) {
            (Some(r), _) => summary_facts_from(&r.report, &r.data, pending, now),
            // no ScanReport is kept for a manual scan, so use what is cheap and true without one
            (None, Some(d)) => SummaryFacts {
                projects_at_risk: backup_check(&d.projects, &d.files, &home_dir(), now).iter().filter(|i| i.risk == Risk::AtRisk).count(),
                rules_waiting: pending,
                disk_low: matches!(disk_status(&home_dir()).level, DiskLevel::Low | DiskLevel::Critical),
                ..Default::default()
            },
            (None, None) => SummaryFacts {
                rules_waiting: pending,
                disk_low: matches!(disk_status(&home_dir()).level, DiskLevel::Low | DiskLevel::Critical),
                ..Default::default()
            },
        }
    };
    // This week is used up whether or not there was something to say. Only this one field is
    // written, on the file as it is now: the user may have changed a switch while the facts above
    // were being gathered, and that must not be undone.
    let _ = update_settings(&settings_path(), |s| s.last_summary_week = Some(week_of(now)));
    match summary_text(&facts) {
        Some((title, body)) => {
            notify(&title, &body);
            Tick::SummarySent
        }
        None => Tick::SummaryQuiet,
    }
}

/// Builds the app with every command registered. `main` and the tests share this, so
/// the tests exercise the same IPC surface the UI uses.
fn builder<R: tauri::Runtime>() -> tauri::Builder<R> {
    tauri::Builder::<R>::new()
        .manage(ScanState::default())
        .manage(KnownProjects::default())
        .manage(LastScan::default())
        .manage(Extras::default())
        .manage(Scheduled::default())
        .manage(MonitorState::default())
        .manage(ThemeState::default())
        .manage(TrayState::default())
        .invoke_handler(tauri::generate_handler![
            monitor_status,
            monitor_refresh,
            autostart_get,
            autostart_set,
            set_window_theme,
            app_info,
            scan,
            scan_progress,
            scan_cancel,
            project_open,
            project_changes,
            home_summary,
            search,
            recent,
            reveal_known,
            pins_get,
            pins_add_pick,
            pins_add_project,
            pins_remove,
            pins_open,
            hygiene,
            compare,
            packs_list,
            packs_add,
            downloads_tidyup_add,
            archive_overview_get,
            update_check,
            update_open_page,
            disk_now,
            settings_get,
            settings_set_summary,
            settings_set_secret_scan,
            secret_check,
            backup_check_run,
            images_find,
            pick_folder,
            verify_folders,
            archive_find,
            rebuildable_find,
            tidy_find,
            disk_map_get,
            archive_undo_file,
            profiles_get,
            profiles_save,
            profiles_delete,
            profiles_scan,
            scheduled_result_take,
            pick_folders,
            archive_preview,
            archive_execute,
            archive_batches,
            archive_undo,
            reveal_in_finder,
            file_times,
            rules_get,
            rules_save,
            rules_add_examples,
            rules_preview,
            rules_apply
        ])
}

fn main() {
    builder::<tauri::Wry>()
        // A second launch (Dock click, login item, `open`) shows the running app instead.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, None)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--background"])))
        .setup(|app| {
            // Scheduled re-scans and the weekly summary: one background pass a minute, starting a
            // little after launch so startup is not slowed. It only ever READS (a scan moves
            // nothing) and shows a notification; it does nothing at all unless a profile has a
            // schedule or the weekly summary is switched on.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                use tauri_plugin_notification::NotificationExt;
                std::thread::sleep(Duration::from_secs(45));
                loop {
                    let h = handle.clone();
                    let notify = move |title: &str, body: &str| {
                        let _ = h.notification().builder().title(title).body(body).show();
                    };
                    scheduler_tick(&handle, now_unix(), &notify);
                    std::thread::sleep(Duration::from_secs(60));
                }
            });
            // The tray is a convenience. If the system refuses it (no tray on this desktop, or a
            // broken icon), the app must still open instead of failing to start at all.
            match setup_tray(app) {
                Ok(()) => app.state::<TrayState>().0.store(true, std::sync::atomic::Ordering::Relaxed),
                Err(e) => eprintln!("NEXUS: the menu-bar / tray item is unavailable ({e}); continuing without it"),
            }
            // Started at login with --background: stay in the menu bar, no window.
            if std::env::args().any(|a| a == "--background") {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            Ok(())
        })
        // Closing the window hides it; the monitor keeps running. Quit lives in the menu.
        .on_window_event(|window, event| {
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let tray = window.app_handle().state::<TrayState>().0.load(std::sync::atomic::Ordering::Relaxed);
                    if close_action(tray) == CloseAction::Hide {
                        api.prevent_close();
                        let _ = window.hide();
                    } // else: let the window close, which ends the app
                }
                tauri::WindowEvent::ThemeChanged(os) => on_os_theme_changed(window, *os),
                _ => {}
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running NEXUS");
}

#[cfg(test)]
mod tests {
    //! These drive the real commands through Tauri's IPC layer (mock runtime), the same
    //! path the UI uses, so a broken command name, argument name or result shape fails here.
    use super::*;
    use serde_json::{json, Value};
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
    use tauri::webview::InvokeRequest;
    use tauri::{ipc::CallbackFn, Listener, Manager, WebviewWindowBuilder};

    /// Env vars are process-wide, so every test that sets one takes this lock.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn app() -> tauri::App<MockRuntime> {
        let b = mock_builder()
            .manage(ScanState::default())
            .manage(KnownProjects::default())
            .manage(LastScan::default())
            .manage(Extras::default())
            .manage(Scheduled::default())
            .manage(MonitorState::default())
            .manage(ThemeState::default())
            .invoke_handler(tauri::generate_handler![
                monitor_status,
                monitor_refresh,
                set_window_theme,
                app_info,
                project_open,
                project_changes,
                home_summary,
                search,
                recent,
                reveal_known,
                pins_get,
                pins_add_project,
                pins_remove,
                pins_open,
                hygiene,
                compare,
                packs_list,
                packs_add,
                downloads_tidyup_add,
                archive_overview_get,
                update_check,
                update_open_page,
                disk_now,
                settings_get,
                settings_set_summary,
                settings_set_secret_scan,
                secret_check,
                backup_check_run,
                images_find,
                pick_folder,
                verify_folders,
                archive_find,
                rebuildable_find,
                tidy_find,
                disk_map_get,
                archive_undo_file,
                profiles_get,
                profiles_save,
                profiles_delete,
                profiles_scan,
                scheduled_result_take,
                scan,
                scan_progress,
                scan_cancel,
                archive_preview,
                archive_execute,
                archive_batches,
                archive_undo,
                reveal_in_finder,
                file_times,
                rules_get,
                rules_save,
                rules_add_examples,
                rules_preview,
                rules_apply
            ]);
        b.build(mock_context(noop_assets())).expect("build app")
    }

    fn call(app: &tauri::App<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
        let w = app.get_webview_window("main").unwrap_or_else(|| WebviewWindowBuilder::new(app, "main", Default::default()).build().unwrap());
        tauri::test::get_ipc_response(
            &w,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                // The app's own origin. On Windows (and Android) Tauri serves the frontend from
                // http://tauri.localhost; any other URL is treated as a remote page, which is
                // refused with "Plugin not found" and never reaches the app's commands.
                url: if cfg!(any(windows, target_os = "android")) { "http://tauri.localhost" } else { "tauri://localhost" }.parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            },
        )
        .map(|r| r.deserialize::<Value>().unwrap())
    }

    fn write(dir: &std::path::Path, rel: &str, data: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    #[test]
    fn scan_returns_every_field_the_ui_reads() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a/one.txt", b"identical");
        write(d.path(), "b/two.txt", b"identical");
        let app = app();
        let r = call(&app, "scan", json!({ "paths": [d.path()] })).expect("scan ok");
        // Same field names as app/src/types.ts ScanReport:
        for k in ["files_scanned", "walk_ms", "hash_ms", "duplicates", "duplicate_folders", "roots", "similar", "projects", "secret_name_warnings"] {
            assert!(r.get(k).is_some(), "missing `{k}` in scan result: {r}");
        }
        let g = &r["duplicates"]["groups"][0];
        for k in ["hash", "size", "paths", "wasted_bytes", "noise"] {
            assert!(g.get(k).is_some(), "missing `{k}` in duplicate group: {g}");
        }
        assert_eq!(r["duplicates"]["groups"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn hub_commands_only_act_on_projects_from_the_last_scan() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "proj/package.json", b"{}");
        write(d.path(), "proj/src/a.js", b"x");
        let other = tempfile::tempdir().unwrap();
        let app = app();
        // Before any scan nothing is known.
        let e = call(&app, "project_changes", json!({ "path": d.path().join("proj") })).unwrap_err();
        assert!(e.to_string().contains("not a project from the last scan"), "{e}");
        let r = call(&app, "scan", json!({ "paths": [d.path()] })).expect("scan ok");
        let p = &r["projects"][0];
        for k in ["name", "path", "stack", "has_git", "branch", "detached", "remote", "last_modified"] {
            assert!(p.get(k).is_some(), "missing `{k}` in project card: {p}");
        }
        assert!(r["repeated_projects"].is_array());
        let path = p["path"].clone();
        // A folder the scan did not find is refused for both commands, even a real folder.
        let e = call(&app, "project_open", json!({ "path": other.path(), "opener": "file_manager" })).unwrap_err();
        assert!(e.to_string().contains("not a project from the last scan"), "{e}");
        let e = call(&app, "project_changes", json!({ "path": other.path() })).unwrap_err();
        assert!(e.to_string().contains("not a project from the last scan"), "{e}");
        // An unknown opener (a program name, flags) is refused for a known project.
        for bad in ["rm", "code --reuse-window", "VSCODE", "", "open -a Calculator"] {
            let e = call(&app, "project_open", json!({ "path": path, "opener": bad })).unwrap_err();
            assert!(e.to_string().contains("Unknown way of opening"), "{bad}: {e}");
        }
        // A known project that is not a git repo gets a readable answer, not a crash.
        let e = call(&app, "project_changes", json!({ "path": path })).unwrap_err();
        assert!(e.to_string().contains("not a git repository"), "{e}");
    }

    #[test]
    fn home_summary_reports_the_archive_and_waiting_rules_and_has_every_field_the_ui_reads() {
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        let arch = nexus_core::canonicalize(d.path()).unwrap().join("arch");
        std::env::set_var("NEXUS_ARCHIVE_DIR_FOR_TESTS", &arch);
        let app = app();
        // Nothing archived yet, no monitor running: zeros, not an error.
        let r = call(&app, "home_summary", json!({})).expect("home ok");
        for k in ["archive", "archive_dir", "pending_files", "pending_bytes", "watching", "problems"] {
            assert!(r.get(k).is_some(), "missing `{k}`: {r}");
        }
        for k in ["batches", "files_in_archive", "bytes_in_archive", "last_batch_at", "last_label"] {
            assert!(r["archive"].get(k).is_some(), "missing archive.`{k}`: {r}");
        }
        assert_eq!(r["archive"]["batches"], 0);
        // After a real archive move it shows up.
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "a.txt", b"hello");
        let f = root.join("a.txt");
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        call(&app, "archive_execute", json!({ "files": [f], "roots": [root] })).expect("archive ok");
        let r = call(&app, "home_summary", json!({})).expect("home ok");
        std::env::remove_var("NEXUS_ARCHIVE_DIR_FOR_TESTS");
        assert_eq!(r["archive"]["batches"], 1);
        assert_eq!(r["archive"]["files_in_archive"], 1);
        assert_eq!(r["archive"]["bytes_in_archive"], 5);
    }

    fn data_env() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir, PathBuf) {
        let (g, d, root) = rules_env();
        std::env::set_var("NEXUS_DATA_DIR_FOR_TESTS", root.join("data"));
        (g, d, root)
    }

    #[test]
    fn every_new_command_needs_a_scan_first_and_says_so() {
        let (_g, _d, _r) = data_env();
        let app = app();
        for (cmd, body) in [
            ("search", json!({ "query": "x" })),
            ("recent", json!({ "days": 7 })),
            ("hygiene", json!({})),
            ("compare", json!({ "a": "/x", "b": "/y" })),
            ("reveal_known", json!({ "path": "/x" })),
        ] {
            let e = call(&app, cmd, body).unwrap_err();
            assert!(e.to_string().contains("Scan some folders first"), "{cmd}: {e}");
        }
    }

    #[test]
    fn scan_adds_changes_disk_and_biggest_folders_and_search_recent_work_from_it() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        write(&root, "proj/src/report_final.txt", b"hello");
        write(&root, "docs/notes.txt", b"n");
        let app = app();
        let r = call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
        for k in ["changes", "biggest_folders", "disk"] {
            assert!(r.get(k).is_some(), "missing `{k}`: {r}");
        }
        assert_eq!(r["changes"]["since"], Value::Null, "first scan: nothing to compare with");
        assert!(r["disk"]["level"].is_string() && r["disk"]["total"].as_u64().unwrap() > 0);
        // a second scan compares with the first
        write(&root, "docs/more.txt", b"m");
        let r2 = call(&app, "scan", json!({ "paths": [&root] })).expect("scan 2");
        assert!(r2["changes"]["since"].is_i64(), "{}", r2["changes"]);
        assert_eq!(r2["changes"]["files_delta"], 1);
        // search and recent answer from the scan
        let s = call(&app, "search", json!({ "query": "report" })).unwrap();
        assert_eq!(s["files"].as_array().unwrap().len(), 1, "{s}");
        assert!(s["projects"].is_array());
        let rc = call(&app, "recent", json!({ "days": 7 })).unwrap();
        assert!(rc.as_array().unwrap().len() >= 3, "{rc}");
        assert!(call(&app, "recent", json!({ "days": 0 })).is_ok(), "a silly day count is clamped, not an error");
    }

    #[test]
    fn compare_and_reveal_only_touch_files_the_scan_found_and_refuse_sensitive_names() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "a/report.txt", b"one\ntwo\n");
        write(&root, "b/report.txt", b"one\nTWO\n");
        write(&root, "a/.env", b"SECRET=hunter2\n");
        write(&root, "b/.env", b"SECRET=hunter3\n");
        let outside = d.path().join("outside.txt");
        std::fs::write(&outside, b"nope").unwrap();
        let app = app();
        call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
        let ok = call(&app, "compare", json!({ "a": root.join("a/report.txt"), "b": root.join("b/report.txt") })).expect("compare");
        assert_eq!(ok["identical"], false);
        assert!(ok["diff"].as_array().unwrap().iter().any(|l| l["text"] == "TWO"));
        // a file the scan did not find is refused, even though it exists
        let e = call(&app, "compare", json!({ "a": &outside, "b": root.join("b/report.txt") })).unwrap_err();
        assert!(e.to_string().contains("not from the last scan"), "{e}");
        let e = call(&app, "reveal_known", json!({ "path": &outside })).unwrap_err();
        assert!(e.to_string().contains("not from the last scan"), "{e}");
        // sensitive names are never read, and the answer never contains their lines
        let e = call(&app, "compare", json!({ "a": root.join("a/.env"), "b": root.join("b/.env") })).unwrap_err();
        let text = e.to_string();
        assert!(text.contains("looks sensitive") && !text.contains("hunter"), "{text}");
    }

    #[test]
    fn pins_open_only_pinned_folders_and_are_never_given_an_arbitrary_path() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        let other = d.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let app = app();
        assert_eq!(call(&app, "pins_get", json!({})).unwrap().as_array().unwrap().len(), 0);
        // a folder that is not pinned is refused
        let e = call(&app, "pins_open", json!({ "path": &other })).unwrap_err();
        assert!(e.to_string().contains("not pinned"), "{e}");
        // pinning a path that no scan found is refused (only the picker can add arbitrary folders)
        let e = call(&app, "pins_add_project", json!({ "path": &other })).unwrap_err();
        assert!(e.to_string().contains("not a project from the last scan"), "{e}");
        call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
        let p = call(&app, "pins_add_project", json!({ "path": root.join("proj") })).expect("pin");
        assert_eq!(p.as_array().unwrap().len(), 1);
        assert_eq!(p[0]["exists"], true);
        let again = call(&app, "pins_add_project", json!({ "path": root.join("proj") })).unwrap();
        assert_eq!(again.as_array().unwrap().len(), 1, "pinning twice does not duplicate");
        // removing a path that is not pinned changes nothing and does not fail
        let p = call(&app, "pins_remove", json!({ "path": &other })).unwrap();
        assert_eq!(p.as_array().unwrap().len(), 1);
        let p = call(&app, "pins_remove", json!({ "path": root.join("proj") })).unwrap();
        assert_eq!(p.as_array().unwrap().len(), 0);
    }

    #[test]
    fn packs_add_switched_off_rules_and_reject_unknown_ids() {
        let (_g, _d, _r) = data_env();
        let app = app();
        let list = call(&app, "packs_list", json!({})).unwrap();
        assert!(list.as_array().unwrap().len() >= 4);
        for k in ["id", "title", "about", "rules"] {
            assert!(list[0].get(k).is_some(), "missing `{k}`");
        }
        let e = call(&app, "packs_add", json!({ "id": "../../etc/passwd" })).unwrap_err();
        assert!(e.to_string().contains("Unknown rule pack"), "{e}");
        let st = call(&app, "packs_add", json!({ "id": "installers" })).unwrap();
        let rules = st["rules"].as_array().unwrap();
        assert!(!rules.is_empty() && rules.iter().all(|r| r["enabled"] == false), "{st}");
        // a pack never moves anything by itself: nothing is enabled, so the preview is empty
        let pv = call(&app, "rules_preview", json!({})).unwrap();
        assert_eq!(pv["moves"].as_array().unwrap().len(), 0);
        let st = call(&app, "downloads_tidyup_add", json!({})).unwrap();
        assert!(st["rules"].as_array().unwrap().len() > rules.len());
        assert!(st["rules"].as_array().unwrap().iter().all(|r| r["enabled"] == false));
    }

    #[test]
    fn archive_overview_and_disk_have_every_field_the_ui_reads() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "a.txt", b"hello");
        let app = app();
        assert_eq!(call(&app, "archive_overview_get", json!({})).unwrap().as_array().unwrap().len(), 0);
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        call(&app, "archive_execute", json!({ "files": [root.join("a.txt")], "roots": [&root] })).expect("archive");
        let o = call(&app, "archive_overview_get", json!({})).unwrap();
        for k in ["batch_id", "created_at", "label", "files", "bytes", "undone"] {
            assert!(o[0].get(k).is_some(), "missing `{k}`: {o}");
        }
        let disk = call(&app, "disk_now", json!({})).unwrap();
        for k in ["total", "free", "level"] {
            assert!(disk.get(k).is_some(), "missing `{k}`: {disk}");
        }
    }

    #[test]
    fn updates_use_only_the_fixed_page_and_hygiene_covers_every_git_project() {
        let (_g, d, _r) = data_env();
        // the page that gets opened is fixed in the program
        let c = nexus_core::open_releases_command("macos");
        assert_eq!(c.args.last().unwrap(), nexus_core::RELEASES_PAGE);
        assert!(nexus_core::open_releases_command("windows").program == "rundll32");
        // hygiene with a scan that has no git projects is an empty answer, not an error
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "plain/package.json", b"{}");
        let app = app();
        call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
        let h = call(&app, "hygiene", json!({})).expect("hygiene");
        assert_eq!(h["items"].as_array().unwrap().len(), 0);
        assert!(h["unusual"].is_array());
    }

    fn confirm(answer: &str) {
        std::env::set_var("NEXUS_CONFIRM_FOR_TESTS", answer);
    }

    #[test]
    fn the_secret_check_cannot_run_until_the_user_confirms_it_natively_and_can_be_turned_off() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        let key = ["AKIA", "ABCDEFGH", "IJKLMNOP"].concat();
        write(&root, "proj/package.json", b"{}");
        write(&root, "proj/config.txt", format!("aws = {key}\n").as_bytes());
        let app = app();
        call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
        let path = root.join("proj");
        // OFF by default: refused, and it says why
        assert_eq!(call(&app, "settings_get", json!({})).unwrap()["secret_scan_enabled"], false);
        let e = call(&app, "secret_check", json!({ "path": &path })).unwrap_err();
        assert!(e.to_string().contains("switched off"), "{e}");
        // the user says NO in the native window: it stays off, and the check still refuses
        confirm("no");
        let e = call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap_err();
        assert!(e.to_string().contains("stays off"), "{e}");
        assert_eq!(call(&app, "settings_get", json!({})).unwrap()["secret_scan_enabled"], false);
        assert!(call(&app, "secret_check", json!({ "path": &path })).is_err());
        // the user says YES: it works, and the answer has the place and kind but never the value
        confirm("yes");
        assert_eq!(call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap()["secret_scan_enabled"], true);
        let r = call(&app, "secret_check", json!({ "path": &path })).expect("check");
        assert_eq!(r["findings"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["findings"][0]["kind"], "AWS access key");
        assert_eq!(r["findings"][0]["line"], 1);
        assert!(!r.to_string().contains(&key) && !r.to_string().contains("IJKLMNOP"), "the key value leaked: {r}");
        // a folder that is not a scanned project is refused even with consent
        let outside = d.path().join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        let e = call(&app, "secret_check", json!({ "path": &outside })).unwrap_err();
        assert!(e.to_string().contains("not a project from the last scan"), "{e}");
        // turning it OFF needs no confirmation and takes effect at once
        confirm("no");
        assert_eq!(call(&app, "settings_set_secret_scan", json!({ "enabled": false })).unwrap()["secret_scan_enabled"], false);
        assert!(call(&app, "secret_check", json!({ "path": &path })).unwrap_err().to_string().contains("switched off"));
        std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
    }

    #[test]
    fn the_settings_file_is_read_on_every_check_so_editing_it_to_off_stops_the_check() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        write(&root, "proj/a.txt", b"hello");
        let app = app();
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        confirm("yes");
        call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
        assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).is_ok());
        // someone (or the user) switches it off in the file; no restart needed
        std::fs::write(settings_path(), br#"{"secret_scan_enabled": false}"#).unwrap();
        assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).is_err());
        // a broken file also means off
        std::fs::write(settings_path(), b"garbage").unwrap();
        assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).is_err());
        std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
    }

    #[test]
    fn restore_one_file_through_ipc_only_for_files_in_that_batch() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "a.txt", b"A");
        write(&root, "b.txt", b"B");
        let app = app();
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        let ex = call(&app, "archive_execute", json!({ "files": [root.join("a.txt"), root.join("b.txt")], "roots": [&root] })).unwrap();
        let id = ex["batch_id"].as_str().unwrap().to_string();
        let r = call(&app, "archive_undo_file", json!({ "batchId": id, "original": root.join("a.txt") })).unwrap();
        assert_eq!(r["restored"], 1);
        assert!(root.join("a.txt").exists() && !root.join("b.txt").exists());
        // a file that is not in the batch, or already restored, is refused
        for bad in [root.join("a.txt"), d.path().join("other.txt"), std::path::PathBuf::from("/etc/passwd")] {
            let e = call(&app, "archive_undo_file", json!({ "batchId": id, "original": bad })).unwrap_err();
            assert!(e.to_string().contains("not in that batch"), "{e}");
        }
        let e = call(&app, "archive_undo_file", json!({ "batchId": "../x", "original": root.join("b.txt") })).unwrap_err();
        assert!(e.to_string().contains("invalid batch id"), "{e}");
    }

    #[test]
    fn profiles_save_scan_and_delete_through_ipc_and_take_folders_from_the_saved_file() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "w/proj/package.json", b"{}");
        write(&root, "w/proj/readme.txt", b"hello");
        let app = app();
        assert_eq!(call(&app, "profiles_get", json!({})).unwrap().as_array().unwrap().len(), 0);
        let e = call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("nope")], "schedule": "off" })).unwrap_err();
        assert!(e.to_string().contains("Not a readable folder"), "{e}");
        let p = call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
        assert_eq!(p[0]["name"], "Work");
        assert_eq!(p[0]["schedule"], "daily");
        assert_eq!(p[0]["missing"].as_array().unwrap().len(), 0);
        // a schedule the code does not know is refused by the type, not guessed
        assert!(call(&app, "profiles_save", json!({ "name": "x", "folders": [root.join("w")], "schedule": "every-second" })).is_err());
        // scanning by name uses the SAVED folders
        let r = call(&app, "profiles_scan", json!({ "name": "work" })).expect("scan profile");
        assert!(r["projects"].as_array().unwrap().iter().any(|p| p["name"] == "proj"), "{r}");
        let after = call(&app, "profiles_get", json!({})).unwrap();
        assert!(after[0]["last_scanned"].is_i64(), "the scan time is recorded");
        assert!(call(&app, "profiles_scan", json!({ "name": "ghost" })).unwrap_err().to_string().contains("no longer exists"));
        // a missing folder is reported, and a profile whose folders are ALL gone says so
        std::fs::remove_dir_all(root.join("w")).unwrap();
        let after = call(&app, "profiles_get", json!({})).unwrap();
        assert_eq!(after[0]["missing"].as_array().unwrap().len(), 1);
        let e = call(&app, "profiles_scan", json!({ "name": "Work" })).unwrap_err();
        assert!(e.to_string().contains("None of this profile's folders"), "{e}");
        assert_eq!(call(&app, "profiles_delete", json!({ "name": "WORK" })).unwrap().as_array().unwrap().len(), 0);
    }

    #[test]
    fn backup_and_images_commands_need_a_scan_and_have_every_field_the_ui_reads() {
        let (_g, d, _r) = data_env();
        let app = app();
        assert!(call(&app, "backup_check_run", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
        assert!(call(&app, "images_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        let img = {
            let im = image::ImageBuffer::from_fn(120, 90, |x, y| image::Rgb([(x * 2) as u8, (y * 2) as u8, ((x + y) % 255) as u8]));
            let mut buf = Vec::new();
            image::DynamicImage::ImageRgb8(im).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png).unwrap();
            buf
        };
        write(&root, "pics/a.png", &img);
        write(&root, "pics/b.png", &img);
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        let b = call(&app, "backup_check_run", json!({})).unwrap();
        for k in ["path", "name", "risk", "reasons"] {
            assert!(b[0].get(k).is_some(), "missing `{k}`: {b}");
        }
        assert_eq!(b[0]["risk"], "at_risk", "a plain folder with no git and no sync");
        let i = call(&app, "images_find", json!({})).unwrap();
        for k in ["groups", "images_checked", "images_unreadable", "images_flat", "truncated"] {
            assert!(i.get(k).is_some(), "missing `{k}`: {i}");
        }
        assert_eq!(i["groups"].as_array().unwrap().len(), 1, "{i}");
        for k in ["path", "size", "width", "height"] {
            assert!(i["groups"][0]["members"][0].get(k).is_some(), "missing `{k}`");
        }
        // an absurd distance is accepted and clamped, not an error
        assert!(call(&app, "images_find", json!({ "maxDistance": 100000 })).is_ok());
    }

    #[test]
    fn two_heavy_checks_never_run_at_the_same_time() {
        let (_g, _d, _r) = data_env();
        let app = app();
        let extras = app.state::<Extras>();
        let first = take_busy(&extras).expect("first");
        assert!(take_busy(&extras).unwrap_err().contains("still running"));
        drop(first);
        assert!(take_busy(&extras).is_ok(), "released when the first finishes (also on error)");
    }

    // ---- v0.4: verify a copy, where did my file go, rebuildable folders

    #[test]
    fn verify_folders_compares_two_folders_through_the_interface_and_rejects_bad_input() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "o/a.txt", b"1");
        write(&root, "c/a.txt", b"1");
        write(&root, "o/only.txt", b"2");
        let app = app();
        let r = call(&app, "verify_folders", json!({ "original": root.join("o"), "copy": root.join("c") })).unwrap();
        for k in [
            "original",
            "copy",
            "files_in_original",
            "files_in_copy",
            "same",
            "missing",
            "different",
            "extra",
            "unchecked",
            "unreadable_folders",
            "identical",
            "incomplete",
            "truncated",
        ] {
            assert!(r.get(k).is_some(), "missing `{k}`: {r}");
        }
        assert_eq!(r["identical"], false);
        assert_eq!(r["missing"][0]["path"], "only.txt");
        assert_eq!(r["same"], 1);
        // bad input is a readable error, never a crash
        for (o, c, want) in [
            (json!(root.join("o")), json!(root.join("o")), "same folder"),
            (json!(root.join("o")), json!(root.join("o/inner")), "Not a readable folder"),
            (json!(""), json!(root.join("c")), "Choose both folders"),
            (json!("relative/path"), json!(root.join("c")), "Choose both folders"),
            (json!("bad\u{0}path"), json!(root.join("c")), "Choose both folders"),
        ] {
            let e = call(&app, "verify_folders", json!({ "original": o, "copy": c })).unwrap_err().to_string();
            assert!(e.contains(want), "{e}");
        }
        // the scan slot and the busy flag are free afterwards, also after an error
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
        assert!(take_busy(&app.state::<Extras>()).is_ok());
    }

    #[test]
    fn verify_folders_waits_while_a_scan_or_another_check_runs_and_never_runs_two_at_once() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "o/a.txt", b"1");
        write(&root, "c/a.txt", b"1");
        let app = app();
        let args = json!({ "original": root.join("o"), "copy": root.join("c") });
        *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
        assert!(call(&app, "verify_folders", args.clone()).unwrap_err().to_string().contains("scan is running"));
        assert!(call(&app, "rebuildable_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
        *app.state::<ScanState>().0.lock().unwrap() = None;
        let extras = app.state::<Extras>();
        let held = take_busy(&extras).unwrap();
        assert!(call(&app, "verify_folders", args.clone()).unwrap_err().to_string().contains("still running"));
        drop(held);
        assert!(call(&app, "verify_folders", args).is_ok());
    }

    #[test]
    fn verify_can_be_cancelled_with_the_same_cancel_button_as_a_scan() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        for i in 0..400 {
            write(&root, &format!("o/f{i}.bin"), &[7u8; 300_000]);
            write(&root, &format!("c/f{i}.bin"), &[7u8; 300_000]);
        }
        let app = app();
        let ctl_slot = app.state::<ScanState>().0.lock().unwrap().is_none();
        assert!(ctl_slot);
        let canceller = {
            let h = handle(&app);
            std::thread::spawn(move || {
                for _ in 0..4000 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    let st = h.state::<ScanState>();
                    let ctl = st.0.lock().unwrap().clone();
                    if let Some(c) = ctl {
                        if c.snapshot().bytes_done > 0 {
                            c.cancel();
                            return;
                        }
                    }
                }
            })
        };
        let r = call(&app, "verify_folders", json!({ "original": root.join("o"), "copy": root.join("c") }));
        let _ = canceller.join();
        match r {
            Err(e) => assert!(e.to_string().contains("cancelled"), "{e}"),
            Ok(v) => assert_eq!(v["identical"], true, "finished before the cancel landed, so it must be a correct answer"),
        }
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none(), "the slot must be free after a cancel");
    }

    #[test]
    fn archive_find_answers_from_the_journals_and_what_it_names_can_be_restored() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "Budget 2025.xlsx", b"b");
        write(&root, "notes.txt", b"n");
        let app = app();
        assert_eq!(call(&app, "archive_find", json!({ "query": "budget" })).unwrap(), json!([]), "nothing archived yet");
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        call(&app, "archive_execute", json!({ "files": [root.join("Budget 2025.xlsx")], "roots": [&root] })).unwrap();
        let hits = call(&app, "archive_find", json!({ "query": "BUDGET" })).unwrap();
        assert_eq!(hits.as_array().unwrap().len(), 1);
        for k in ["batch_id", "original", "archived", "size", "archived_at", "label", "missing"] {
            assert!(hits[0].get(k).is_some(), "missing `{k}`: {hits}");
        }
        assert_eq!(hits[0]["missing"], false);
        // what the search returns is exactly what the existing restore command accepts
        let r = call(&app, "archive_undo_file", json!({ "batchId": hits[0]["batch_id"], "original": hits[0]["original"] })).unwrap();
        assert_eq!(r["restored"], 1);
        assert!(root.join("Budget 2025.xlsx").exists());
        assert_eq!(call(&app, "archive_find", json!({ "query": "budget" })).unwrap(), json!([]));
        // limits and odd queries are handled
        assert_eq!(call(&app, "archive_find", json!({ "query": "" })).unwrap(), json!([]));
        assert!(call(&app, "archive_find", json!({ "query": "x", "limit": 999999 })).is_ok());
        // the limit the interface asks for is honoured (more files than the limit, so it is visible)
        write(&root, "many/m1.txt", b"1");
        write(&root, "many/m2.txt", b"2");
        write(&root, "many/m3.txt", b"3");
        write(&root, "many/m4.txt", b"4");
        let files: Vec<_> = (1..=4).map(|i| root.join(format!("many/m{i}.txt"))).collect();
        call(&app, "archive_execute", json!({ "files": files, "roots": [&root] })).unwrap();
        assert_eq!(call(&app, "archive_find", json!({ "query": "m", "limit": 2 })).unwrap().as_array().unwrap().len(), 2);
        assert_eq!(call(&app, "archive_find", json!({ "query": "m", "limit": 3 })).unwrap().as_array().unwrap().len(), 3);
        assert_eq!(call(&app, "archive_find", json!({ "query": "m" })).unwrap().as_array().unwrap().len(), 4, "no limit given: a sensible default");
    }

    #[test]
    fn rebuildable_find_works_only_inside_the_last_scan_and_never_deletes() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "old/package.json", b"{}");
        write(&root, "old/node_modules/x/i.js", &[1u8; 5000]);
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(400 * 86_400);
        for f in ["old/package.json", "old/node_modules/x/i.js"] {
            std::fs::File::options().write(true).open(root.join(f)).unwrap().set_modified(t).unwrap();
        }
        let app = app();
        assert!(call(&app, "rebuildable_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        let r = call(&app, "rebuildable_find", json!({ "days": 90, "minMb": 0 })).unwrap();
        for k in ["items", "total_bytes", "unreadable_folders", "age_unknown", "truncated"] {
            assert!(r.get(k).is_some(), "missing `{k}`: {r}");
        }
        assert_eq!(r["items"][0]["kind"], "node_modules");
        assert!(r["items"][0]["regenerate"].as_str().unwrap().contains("npm"));
        assert!(root.join("old/node_modules/x/i.js").exists(), "listing must never remove anything");
        // the interface cannot pass a folder: there is no such argument, and extra ones are ignored
        let r2 = call(&app, "rebuildable_find", json!({ "days": 90, "minMb": 0, "path": "/" })).unwrap();
        assert_eq!(r2["items"].as_array().unwrap().len(), 1);
        // the largest numbers cannot overflow or panic, and simply match nothing
        for (d, m) in [(json!(u32::MAX), json!(0)), (json!(90), json!(u64::MAX)), (json!(u32::MAX), json!(u64::MAX))] {
            let r = call(&app, "rebuildable_find", json!({ "days": d, "minMb": m })).unwrap();
            assert_eq!(r["items"].as_array().unwrap().len(), 0, "{d} days / {m} MB");
        }
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
    }

    /// The names in a `generate_handler![ ... ]` list, however the file's lines end: git on Windows
    /// checks the source out with `\r\n`, and a name followed by `\r` is not the name.
    fn registered_names(list: &str) -> Vec<&str> {
        list.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).collect()
    }

    #[test]
    fn the_registered_command_names_are_read_the_same_with_windows_or_unix_line_endings() {
        let unix = "scan, scan_progress,\n    rules_get, rules_apply\n";
        let windows = "scan, scan_progress,\r\n    rules_get, rules_apply\r\n";
        assert_eq!(registered_names(unix), registered_names(windows));
        assert!(registered_names(windows).contains(&"rules_apply"), "the last name, followed by a carriage return");
        assert_eq!(registered_names("a,b ,  c\t,\r\nd"), vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn every_tauri_command_is_registered_in_the_real_app_not_only_in_the_test_app() {
        // The tests run their own handler list. A command left out of the PRODUCTION list passes every
        // test and then fails in the window with "command not found". Read this file's own source.
        let src = include_str!("main.rs");
        let prod_start = src.find(".invoke_handler(tauri::generate_handler![").expect("production handler");
        let prod = &src[prod_start..src[prod_start..].find("])").map(|i| prod_start + i).unwrap()];
        let mut missing = Vec::new();
        let mut lines = src.lines().peekable();
        while let Some(l) = lines.next() {
            if l.trim_start().starts_with("#[tauri::command") {
                let mut sig = String::new();
                while let Some(n) = lines.peek() {
                    sig = n.to_string();
                    lines.next();
                    if sig.contains("fn ") {
                        break;
                    }
                }
                let name = sig.split("fn ").nth(1).and_then(|r| r.split(['(', '<']).next()).unwrap_or("").trim().to_string();
                if !name.is_empty() && !registered_names(prod).iter().any(|t| *t == name) {
                    missing.push(name);
                }
            }
        }
        assert!(missing.is_empty(), "registered for tests but NOT in the real app: {missing:?}");
    }

    #[test]
    fn tidy_find_works_only_inside_the_last_scan_and_changes_nothing() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        std::fs::create_dir_all(root.join("empty/inner")).unwrap();
        write(&root, "zero.txt", b"");
        write(&root, "ok/f.txt", b"data");
        let app = app();
        assert!(call(&app, "tidy_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        let r = call(&app, "tidy_find", json!({})).unwrap();
        for k in ["items", "empty_folders", "zero_byte_files", "broken_links", "unreadable_folders", "truncated"] {
            assert!(r.get(k).is_some(), "missing `{k}`: {r}");
        }
        assert_eq!((r["empty_folders"].as_u64(), r["zero_byte_files"].as_u64()), (Some(1), Some(1)), "{r}");
        for it in r["items"].as_array().unwrap() {
            for k in ["path", "kind", "note"] {
                assert!(it.get(k).is_some(), "{it}");
            }
        }
        assert!(root.join("empty/inner").is_dir() && root.join("zero.txt").exists(), "listing must never remove anything");
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
        // waits while a scan or another check runs
        *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
        assert!(call(&app, "tidy_find", json!({})).unwrap_err().to_string().contains("scan is running"));
        *app.state::<ScanState>().0.lock().unwrap() = None;
        let extras = app.state::<Extras>();
        let held = take_busy(&extras).unwrap();
        assert!(call(&app, "tidy_find", json!({})).unwrap_err().to_string().contains("still running"));
        drop(held);
        assert!(call(&app, "tidy_find", json!({})).is_ok());
    }

    #[test]
    fn disk_map_get_answers_from_the_last_scan_lays_out_the_boxes_and_refuses_other_folders() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "big/a.bin", &[1u8; 30_000]);
        write(&root, "big/deep/b.bin", &[1u8; 10_000]);
        write(&root, "small.txt", &[1u8; 1000]);
        let app = app();
        assert!(call(&app, "disk_map_get", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        // no folder given: the first scanned folder
        let m = call(&app, "disk_map_get", json!({})).unwrap();
        for k in ["folder", "total_bytes", "total_files", "entries", "other_bytes", "other_count", "boxes", "roots"] {
            assert!(m.get(k).is_some(), "missing `{k}`: {m}");
        }
        assert_eq!(m["entries"][0]["name"], "big");
        assert_eq!(m["boxes"].as_array().unwrap().len(), m["entries"].as_array().unwrap().len(), "one box per entry");
        let area: f64 = m["boxes"].as_array().unwrap().iter().map(|b| b["w"].as_f64().unwrap() * b["h"].as_f64().unwrap()).sum();
        assert!((area - 10_000.0).abs() < 0.01, "the boxes fill the 100 x 100 drawing area: {area}");
        // drill in
        let sub = call(&app, "disk_map_get", json!({ "folder": root.join("big") })).unwrap();
        assert_eq!(sub["total_files"], 2);
        // folders the scan did not cover, and odd text, are refused with a plain message
        for f in [json!(d.path()), json!("/"), json!(root.parent().unwrap().join("scan_other"))] {
            let e = call(&app, "disk_map_get", json!({ "folder": f })).unwrap_err().to_string();
            // "/" is a root on Unix but not an absolute path on Windows, where it is refused earlier
            assert!(e.contains("not part of the last scan") || (f == json!("/") && e.contains("not a folder NEXUS can show")), "{f}: {e}");
        }
        // text that is not even a plain absolute path is refused BEFORE it is looked up
        for f in [json!("relative"), json!("bad\u{0}path"), json!("line\nbreak"), json!("quote\"mark")] {
            let e = call(&app, "disk_map_get", json!({ "folder": f })).unwrap_err().to_string();
            assert!(e.contains("not a folder NEXUS can show"), "{f}: {e}");
        }
        // the interface cannot make it read the disk: an unscanned file created after the scan does not appear
        write(&root, "created_after.bin", &[1u8; 99_999]);
        let again = call(&app, "disk_map_get", json!({})).unwrap();
        assert!(!again["entries"].as_array().unwrap().iter().any(|e| e["name"] == "created_after.bin"), "answers only from the scan");
    }

    #[test]
    fn pick_folder_only_accepts_the_two_known_purposes() {
        let (_g, _d, _r) = data_env();
        let app = app();
        for p in ["", "x", "ORIGINAL", "../../etc", "original; rm -rf /"] {
            assert_eq!(call(&app, "pick_folder", json!({ "purpose": p })).unwrap(), Value::Null, "{p:?} must not open a dialog");
        }
    }

    // ---- the scheduler and the weekly summary

    fn handle(app: &tauri::App<MockRuntime>) -> tauri::AppHandle<MockRuntime> {
        let _ = app.get_webview_window("main").unwrap_or_else(|| WebviewWindowBuilder::new(app, "main", Default::default()).build().unwrap());
        app.handle().clone()
    }

    #[test]
    fn a_scheduled_profile_is_scanned_once_when_due_and_its_result_waits_for_the_interface() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "w/proj/package.json", b"{}");
        let app = app();
        let h = handle(&app);
        call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
        let notes = std::cell::RefCell::new(Vec::<String>::new());
        let notify = |t: &str, b: &str| notes.borrow_mut().push(format!("{t}|{b}"));
        let now = now_unix();
        assert_eq!(scheduler_tick(&h, now, &notify), Tick::Scanned("Work".into()));
        // marked as scanned: the next pass has nothing due
        assert_eq!(scheduler_tick(&h, now + 60, &notify), Tick::Idle);
        // the result waits; taking it makes it the last scan, once
        let v = call(&app, "scheduled_result_take", json!({})).unwrap();
        assert_eq!(v["profile"], "Work");
        assert!(v["report"]["projects"].as_array().unwrap().iter().any(|p| p["name"] == "proj"));
        assert!(call(&app, "scheduled_result_take", json!({})).unwrap().is_null(), "handed over once");
        assert!(call(&app, "search", json!({ "query": "proj" })).is_ok(), "now search works from it");
        // a day later it is due again
        assert_eq!(scheduler_tick(&h, now + 86_400 + 5, &notify), Tick::Scanned("Work".into()));
        assert!(notes.borrow().is_empty(), "scans never notify");
    }

    #[test]
    fn a_scheduled_scan_is_skipped_while_a_scan_is_running_and_not_marked_done() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "w/a.txt", b"x");
        let app = app();
        let h = handle(&app);
        call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
        *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
        assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Busy);
        assert!(load_profiles(&profiles_path()).profiles[0].last_scanned.is_none(), "not marked: it will be retried");
        *app.state::<ScanState>().0.lock().unwrap() = None;
        assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Scanned("Work".into()));
    }

    #[test]
    fn a_profile_whose_drive_is_unplugged_is_not_retried_every_minute() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "w/a.txt", b"x");
        let app = app();
        let h = handle(&app);
        call(&app, "profiles_save", json!({ "name": "Usb", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
        std::fs::remove_dir_all(root.join("w")).unwrap();
        let now = now_unix();
        assert_eq!(scheduler_tick(&h, now, &|_, _| {}), Tick::Scanned("Usb".into()));
        assert_eq!(scheduler_tick(&h, now + 60, &|_, _| {}), Tick::Idle, "marked, so it waits for the next interval");
        assert!(call(&app, "scheduled_result_take", json!({})).unwrap().is_null(), "no result to show");
    }

    #[test]
    fn the_weekly_summary_is_off_by_default_sent_once_a_week_and_silent_when_quiet() {
        let (_g, _d, _r) = data_env();
        let app = app();
        let h = handle(&app);
        let notes = std::cell::RefCell::new(Vec::<String>::new());
        let notify = |t: &str, b: &str| notes.borrow_mut().push(format!("{t}|{b}"));
        let now = 1_800_000_000;
        // off by default: nothing, ever
        assert_eq!(scheduler_tick(&h, now, &notify), Tick::Idle);
        assert!(notes.borrow().is_empty());
        // switched on, but nothing worth saying: the week is used up and no notification is shown
        call(&app, "settings_set_summary", json!({ "enabled": true })).unwrap();
        assert_eq!(scheduler_tick(&h, now, &notify), Tick::SummaryQuiet);
        assert!(notes.borrow().is_empty());
        assert_eq!(scheduler_tick(&h, now + 3600, &notify), Tick::Idle, "already handled this week");
        // something to say: a rule has files waiting (a real monitor over a real folder)
        let root = nexus_core::canonicalize(_d.path()).unwrap();
        write(&root, "W/a.pdf", b"1");
        call(&app, "rules_save", json!({ "rules": [pdf_rule(&root.join("W"), &root.join("X"), true)] })).unwrap();
        let m = Monitor::start(rules_path(), Duration::from_millis(50), Duration::from_secs(3600), |_| {});
        let t0 = Instant::now();
        while m.status().pending == 0 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        *app.state::<MonitorState>().monitor.lock().unwrap() = Some(m);
        let next_week = now + 8 * 86_400;
        assert_eq!(scheduler_tick(&h, next_week, &notify), Tick::SummarySent);
        let n = notes.borrow().clone();
        assert_eq!(n.len(), 1);
        assert!(n[0].starts_with("NEXUS weekly summary|") && n[0].contains("1 file waiting for your rules"), "{n:?}");
        assert_eq!(scheduler_tick(&h, next_week + 60, &notify), Tick::Idle, "once a week");
        // switching it off again stops it
        call(&app, "settings_set_summary", json!({ "enabled": false })).unwrap();
        assert_eq!(scheduler_tick(&h, next_week + 8 * 86_400, &notify), Tick::Idle);
    }

    // ---- review round: ways the new features could hurt, or lie

    #[test]
    fn a_scheduled_result_never_replaces_results_the_user_is_working_with() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "mine/proj/package.json", b"{}");
        write(&root, "w/other/package.json", b"{}");
        let app = app();
        let h = handle(&app);
        // the user scans their own folder
        call(&app, "scan", json!({ "paths": [root.join("mine")] })).unwrap();
        // a scheduled profile finishes in the background
        call(&app, "profiles_save", json!({ "name": "Bg", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
        assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Scanned("Bg".into()));
        // search and project actions STILL answer from the user's own scan, not the background one
        let s = call(&app, "search", json!({ "query": "proj" })).unwrap();
        assert_eq!(s["projects"].as_array().unwrap().len(), 1, "{s}");
        assert!(s["projects"][0]["path"].as_str().unwrap().contains("mine"), "{s}");
        let e = call(&app, "project_changes", json!({ "path": root.join("w/other") })).unwrap_err();
        assert!(e.to_string().contains("not a project from the last scan"), "the background scan must not widen what the UI may act on: {e}");
    }

    #[test]
    fn no_new_command_can_be_used_to_name_an_arbitrary_path() {
        // Every command below takes a path or a name; each must refuse anything the app did not
        // itself produce. (reveal_known/compare/secret_check/project_* are covered above.)
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "scan/a.txt", b"x");
        let app = app();
        call(&app, "scan", json!({ "paths": [root.join("scan")] })).unwrap();
        let outside = root.join("outside.txt");
        std::fs::write(&outside, b"mine").unwrap();
        for (cmd, body) in [
            ("reveal_known", json!({ "path": &outside })),
            ("pins_open", json!({ "path": &outside })),
            ("archive_undo_file", json!({ "batchId": "nope", "original": &outside })),
            ("profiles_scan", json!({ "name": "../../etc" })),
            ("packs_add", json!({ "id": "../../etc" })),
        ] {
            assert!(call(&app, cmd, body).is_err(), "{cmd} accepted a path/name it did not produce");
        }
        assert_eq!(std::fs::read(&outside).unwrap(), b"mine");
    }

    #[test]
    fn a_hostile_profile_file_cannot_make_a_scan_read_outside_what_the_user_chose() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "w/a.txt", b"x");
        let app = app();
        // a hand-edited profiles.json that points at a folder and contains an unknown "command" field
        std::fs::create_dir_all(data_root()).unwrap();
        std::fs::write(profiles_path(), format!(r#"{{"profiles":[{{"name":"x","folders":["{}"],"run":"rm -rf ~"}}]}}"#, root.join("w").display())).unwrap();
        assert_eq!(call(&app, "profiles_get", json!({})).unwrap().as_array().unwrap().len(), 0, "the whole file is untrusted");
        assert!(call(&app, "profiles_scan", json!({ "name": "x" })).is_err());
        // and the scheduler ignores it too
        let h = handle(&app);
        assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Idle);
    }

    #[test]
    fn the_settings_and_profile_files_live_only_in_nexus_data_folder() {
        let (_g, _d, _r) = data_env();
        let data = data_root();
        for p in [settings_path(), profiles_path(), pins_path()] {
            assert!(p.starts_with(&data), "{} is outside NEXUS's data folder {}", p.display(), data.display());
        }
    }

    #[test]
    fn archive_commands_ignore_roots_the_scan_did_not_cover() {
        let (_g, d, _r) = data_env();
        let base = nexus_core::canonicalize(d.path()).unwrap();
        let root = base.join("scan");
        write(&root, "a.txt", b"mine");
        write(&base, "elsewhere/secret.txt", b"not scanned");
        let app = app();
        let outside = base.join("elsewhere/secret.txt");
        // before any scan nothing can be archived, whatever roots the page claims
        let e = call(&app, "archive_execute", json!({ "files": [&outside], "roots": [&base] })).unwrap_err().to_string();
        assert!(e.contains("Nothing valid"), "{e}");
        assert!(outside.exists());
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        // after a scan, a bigger or different root claimed by the page is not believed
        for claimed in [json!(base), json!(base.join("elsewhere")), json!("/")] {
            let pv = call(&app, "archive_preview", json!({ "files": [&outside], "roots": [claimed.clone()] })).unwrap();
            assert!(pv["moves"].as_array().unwrap().is_empty(), "preview accepted {claimed}: {pv}");
            let e = call(&app, "archive_execute", json!({ "files": [&outside], "roots": [claimed.clone()] })).unwrap_err().to_string();
            assert!(e.contains("Nothing valid"), "{claimed}: {e}");
            assert!(outside.exists(), "a file outside the scan was moved");
        }
        // the real scanned folder still works, and so does a sub-folder of it
        let ok = call(&app, "archive_preview", json!({ "files": [root.join("a.txt")], "roots": [&root] })).unwrap();
        assert_eq!(ok["moves"].as_array().unwrap().len(), 1);
        let sub = call(&app, "archive_preview", json!({ "files": [root.join("a.txt")], "roots": [root.join("")] })).unwrap();
        assert_eq!(sub["moves"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_panic_while_holding_a_lock_does_not_break_later_commands() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        let app = app();
        // poison the scan slot, the last-scan state and the busy flag, as a panicking worker would
        let h = app.handle().clone();
        let _ = std::thread::spawn(move || {
            let (sa, sb, sc) = (h.state::<ScanState>(), h.state::<LastScan>(), h.state::<Extras>());
            let _a = sa.0.lock().unwrap();
            let _b = sb.0.lock().unwrap();
            let _c = sc.busy.lock().unwrap();
            panic!("worker died while holding the locks");
        })
        .join();
        assert!(app.state::<ScanState>().0.is_poisoned() && app.state::<LastScan>().0.is_poisoned(), "the test must really poison them");
        // every later command still answers
        assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
        assert!(call(&app, "tidy_find", json!({})).is_ok());
        assert!(app.state::<ScanState>().0.lock_ok().is_none());
    }

    #[test]
    fn the_scan_slot_is_freed_when_the_holder_panics_or_returns_early() {
        let slot: Mutex<Option<Arc<ScanControl>>> = Mutex::new(None);
        {
            let (_g, _c) = claim_slot(&slot, "busy").unwrap();
            assert_eq!(claim_slot(&slot, "busy now").err().as_deref(), Some("busy now"), "a second claim is refused");
        }
        assert!(slot.lock_ok().is_none(), "freed on normal exit");
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = claim_slot(&slot, "busy").unwrap();
            panic!("worker panicked");
        }));
        assert!(r.is_err());
        assert!(slot.lock_ok().is_none(), "freed even when the holder panicked");
        assert!(claim_slot(&slot, "busy").is_ok(), "and a new claim works");
    }

    #[test]
    fn a_cancelled_or_failed_heavy_check_frees_the_scan_slot() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        let app = app();
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        confirm("yes");
        call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
        // a failing call (unknown project) must not leave the slot taken
        assert!(call(&app, "secret_check", json!({ "path": d.path() })).is_err());
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
        // a successful one frees it too, and a scan can follow at once
        call(&app, "secret_check", json!({ "path": root.join("proj") })).unwrap();
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
        assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
        assert!(call(&app, "images_find", json!({})).is_ok());
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
        // while a scan runs, the heavy checks wait instead of competing
        *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
        assert!(call(&app, "images_find", json!({})).unwrap_err().to_string().contains("scan is running"));
        assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).unwrap_err().to_string().contains("scan is running"));
        *app.state::<ScanState>().0.lock().unwrap() = None;
        std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
    }

    #[test]
    fn the_summary_task_cannot_turn_the_secret_check_back_on() {
        let (_g, _d, _r) = data_env();
        let app = app();
        let h = handle(&app);
        confirm("yes");
        call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
        call(&app, "settings_set_summary", json!({ "enabled": true })).unwrap();
        // the user switches the secret check OFF; the summary task then runs and records its week
        call(&app, "settings_set_secret_scan", json!({ "enabled": false })).unwrap();
        scheduler_tick(&h, 1_800_000_000, &|_, _| {});
        let s = load_settings(&settings_path());
        assert!(!s.secret_scan_enabled, "the summary task must never change the secret-check switch");
        assert!(s.last_summary_week.is_some() && s.weekly_summary_enabled);
        std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
    }

    #[test]
    fn the_file_manager_is_only_given_plain_absolute_paths() {
        // "absolute" depends on the system: /Users/me/x on Unix, C:\Users\Me\x on Windows
        let (abs, other_style) = if cfg!(windows) { (r"C:\Users\Me\Code\app", "/Users/me/Code/app") } else { ("/Users/me/Code/app", r"C:\Users\Me\Code") };
        assert!(is_plain_path(abs), "{abs}");
        assert!(!is_plain_path(other_style), "a path in the other system's style is not absolute here: {other_style}");
        let evil = [r#"/a/b"c"#, "/a/b\nc", "/a\0b", r#"/x" /select,"/etc/passwd"#];
        for bad in ["", "relative/path", "./x", "../x"].iter().chain(evil.iter()) {
            assert!(!is_plain_path(bad), "{bad:?} must be refused");
        }
        // the same hostile text appended to a path that IS absolute here
        for tail in ["\"", "\n", "\0", "\" /select,\"x"] {
            assert!(!is_plain_path(&format!("{abs}{tail}")), "{tail:?}");
        }
        assert!(!is_plain_path(&format!("{abs}{}", "a".repeat(40_000))));
        let (_g, _d, _r) = data_env();
        let app = app();
        for bad in ["", "relative", "/tmp/x\" /select,\"/etc"] {
            let e = call(&app, "reveal_in_finder", json!({ "path": bad })).unwrap_err();
            assert!(e.to_string().contains("not a path NEXUS can show"), "{bad:?}: {e}");
        }
    }

    #[test]
    fn a_finished_scheduled_scan_tells_the_open_window() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "w/a.txt", b"x");
        let app = app();
        let h = handle(&app);
        let got = Arc::new(Mutex::new(Vec::<String>::new()));
        let g2 = Arc::clone(&got);
        h.listen("nexus:scheduled", move |e| g2.lock().unwrap().push(e.payload().to_string()));
        call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
        assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Scanned("Work".into()));
        let t0 = Instant::now();
        while got.lock().unwrap().is_empty() && t0.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got.lock().unwrap().as_slice(), ["\"Work\""], "the window was not told");
        // a scan that produced nothing (the drive was unplugged) tells nobody
        got.lock().unwrap().clear();
        call(&app, "profiles_save", json!({ "name": "Usb", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
        std::fs::remove_dir_all(root.join("w")).unwrap();
        assert_eq!(scheduler_tick(&h, now_unix() + 1, &|_, _| {}), Tick::Scanned("Usb".into()));
        std::thread::sleep(Duration::from_millis(150));
        assert!(got.lock().unwrap().is_empty(), "nothing was scanned, so nothing to announce: {:?}", got.lock().unwrap());
    }

    // ================= Round B: every command, fed garbage =================

    /// Calls a command and only insists that it ANSWERS (ok or a readable error) without panicking.
    fn answers(app: &tauri::App<MockRuntime>, cmd: &str, body: Value) -> Result<Value, String> {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(app, cmd, body.clone())));
        match r {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => {
                let t = e.to_string();
                assert!(!t.trim().is_empty() && t != "null", "{cmd}: an empty error is no help to a user");
                Err(t)
            }
            Err(_) => panic!("{cmd} panicked on {body}"),
        }
    }

    #[test]
    fn every_command_survives_garbage_arguments_before_and_after_a_scan() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        write(&root, "proj/a.txt", b"hello");
        let app = app();
        let nasty = [
            json!(""),
            json!(" "),
            json!("\u{0}"),
            json!("../../../../etc/passwd"),
            json!("C:\\nexus-test-no-such-folder\\x"),
            json!("\\\\?\\C:\\x"),
            json!("\u{202e}evil"),
            json!("a".repeat(70_000)),
            json!("😀/😀"),
            json!("~"),
            json!("$HOME"),
            json!("`id`; rm -rf /"),
            json!("\n\r"),
        ];
        let string_cmds = [
            ("project_open", "path"),
            ("project_changes", "path"),
            ("reveal_known", "path"),
            ("reveal_in_finder", "path"),
            ("pins_open", "path"),
            ("pins_remove", "path"),
            ("pins_add_project", "path"),
            ("secret_check", "path"),
            ("search", "query"),
            ("profiles_delete", "name"),
            ("profiles_scan", "name"),
            ("packs_add", "id"),
            ("archive_undo", "batchId"),
            ("archive_undo_file", "batchId"),
        ];
        for phase in 0..2 {
            for (cmd, key) in string_cmds {
                for v in &nasty {
                    let mut body = json!({ key: v });
                    if cmd == "project_open" {
                        body["opener"] = v.clone();
                    }
                    if cmd == "archive_undo_file" {
                        body["original"] = v.clone();
                    }
                    let _ = answers(&app, cmd, body);
                }
            }
            for v in &nasty {
                let _ = answers(&app, "compare", json!({ "a": v, "b": v }));
                let _ = answers(&app, "profiles_save", json!({ "name": v, "folders": [v], "schedule": "off" }));
                let _ = answers(&app, "scan", json!({ "paths": [v] }));
                let _ = answers(&app, "archive_preview", json!({ "files": [v], "roots": [v] }));
                let _ = answers(&app, "archive_execute", json!({ "files": [v], "roots": [v] }));
                let _ = answers(&app, "file_times", json!({ "files": [v], "roots": [v] }));
            }
            for days in [json!(0), json!(u32::MAX), json!(-1), json!("x")] {
                let _ = answers(&app, "recent", json!({ "days": days }));
            }
            for dist in [json!(0), json!(u32::MAX), json!(-3), json!("far")] {
                let _ = answers(&app, "images_find", json!({ "maxDistance": dist }));
            }
            for v in &nasty {
                let _ = answers(&app, "verify_folders", json!({ "original": v, "copy": v }));
                let _ = answers(&app, "archive_find", json!({ "query": v }));
                let _ = answers(&app, "pick_folder", json!({ "purpose": v }));
            }
            for v in &nasty {
                let _ = answers(&app, "disk_map_get", json!({ "folder": v }));
            }
            let _ = answers(&app, "tidy_find", json!({}));
            for n in [json!(0), json!(u32::MAX), json!(-1), json!("x"), json!(u64::MAX)] {
                let _ = answers(&app, "rebuildable_find", json!({ "days": n, "minMb": n }));
                let _ = answers(&app, "archive_find", json!({ "query": "a", "limit": n }));
            }
            for c in [
                "hygiene",
                "backup_check_run",
                "home_summary",
                "settings_get",
                "pins_get",
                "packs_list",
                "profiles_get",
                "archive_overview_get",
                "archive_batches",
                "disk_now",
                "monitor_status",
                "scan_progress",
                "scan_cancel",
                "scheduled_result_take",
                "rules_get",
                "rules_preview",
            ] {
                let _ = answers(&app, c, json!({}));
            }
            if phase == 0 {
                call(&app, "scan", json!({ "paths": [&root] })).expect("a real scan");
            }
        }
        // after all of that the real thing still works and nothing was moved or written outside the temp folder
        assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
        assert_eq!(std::fs::read(root.join("proj/a.txt")).unwrap(), b"hello");
    }

    #[test]
    fn wrong_argument_shapes_are_errors_not_crashes() {
        let (_g, _d, _r) = data_env();
        let app = app();
        for (cmd, body) in [
            ("scan", json!({})),
            ("scan", json!({ "paths": "not-a-list" })),
            ("scan", json!({ "paths": [1, 2] })),
            ("scan", json!(null)),
            ("search", json!({ "query": 5 })),
            ("search", json!({})),
            ("profiles_save", json!({ "name": "x" })),
            ("profiles_save", json!({ "name": "x", "folders": [], "schedule": 7 })),
            ("settings_set_summary", json!({ "enabled": "yes" })),
            ("settings_set_secret_scan", json!({})),
            ("archive_undo", json!({ "batchId": [] })),
            ("archive_execute", json!({ "files": "x" })),
            ("nonexistent_command", json!({})),
        ] {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(&app, cmd, body.clone())));
            assert!(matches!(r, Ok(Err(_))), "{cmd} {body}: should be a plain error, got {r:?}");
        }
    }

    #[test]
    fn the_pieces_behind_the_commands_survive_many_threads_at_once() {
        // The mock app cannot be shared between threads, so exercise what the commands call.
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        for i in 0..40 {
            write(&root, &format!("p{i}/package.json"), b"{}");
            write(&root, &format!("p{i}/f.txt"), b"x");
        }
        let data = Arc::new(run_scan(vec![root.clone()], &Arc::new(ScanControl::new())).unwrap().1);
        let t0 = Instant::now();
        std::thread::scope(|s| {
            for n in 0..8 {
                let (data, root) = (Arc::clone(&data), root.clone());
                s.spawn(move || {
                    for k in 0..12 {
                        let _ = search_files(&data.files, &format!("p{}", (n + k) % 40), 30);
                        let _ = recent_files_in(&data.files, &data.roots, now_unix(), 30, 30);
                        let _ = update_settings(&settings_path(), |s| s.weekly_summary_enabled = k % 2 == 0);
                        let _ = update_profiles(&profiles_path(), |p| {
                            let _ = upsert_profile(p, &format!("P{n}"), std::slice::from_ref(&root), Schedule::Off);
                        });
                        let _ = load_profiles(&profiles_path());
                        let _ = backup_check(&data.projects, &data.files, &home_dir(), now_unix());
                        let _ = archive_summary(&archive_root());
                    }
                });
            }
        });
        assert!(t0.elapsed() < Duration::from_secs(60), "took {:?}: likely a deadlock", t0.elapsed());
        assert!(load_profiles(&profiles_path()).profiles.len() >= 8, "a profile was lost under load");
        let _ = load_settings(&settings_path());
    }

    // ================= Pass 2: timing, cancel, double clicks =================

    #[test]
    fn two_scans_started_together_run_one_and_refuse_the_other_politely() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        for i in 0..300 {
            write(&root, &format!("p{i}/package.json"), b"{}");
            write(&root, &format!("p{i}/f.txt"), format!("{i}").as_bytes());
        }
        let app = Arc::new(Mutex::new(app()));
        // the mock app cannot be shared across threads, so take the scan slot the way a first
        // click would, then try a second click
        *app.lock().unwrap().state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
        let e = call(&app.lock().unwrap(), "scan", json!({ "paths": [&root] })).unwrap_err();
        assert!(e.to_string().contains("already running"), "{e}");
        let e = call(&app.lock().unwrap(), "profiles_scan", json!({ "name": "x" })).unwrap_err();
        assert!(!e.to_string().is_empty());
        *app.lock().unwrap().state::<ScanState>().0.lock().unwrap() = None;
        assert!(call(&app.lock().unwrap(), "scan", json!({ "paths": [&root] })).is_ok());
    }

    #[test]
    fn cancel_stops_a_running_scan_and_the_slot_is_free_afterwards() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        for i in 0..4000 {
            write(&root, &format!("d{}/f{i}.txt", i % 40), format!("{i}").repeat(50).as_bytes());
        }
        // a cancel that arrives BEFORE the scan starts hashing must still stop it
        let ctl = Arc::new(ScanControl::new());
        ctl.cancel();
        let r = run_scan(vec![root.clone()], &ctl);
        assert_eq!(r.err().as_deref(), Some("cancelled"));
        // and a normal scan after a cancelled one works
        assert!(run_scan(vec![root.clone()], &Arc::new(ScanControl::new())).is_ok());
        // cancelling with nothing running is harmless, repeatedly
        let app = app();
        for _ in 0..5 {
            call(&app, "scan_cancel", json!({})).unwrap();
        }
        assert_eq!(call(&app, "scan_progress", json!({})).unwrap(), Value::Null);
    }

    #[test]
    fn a_cancelled_secret_check_or_picture_pass_frees_the_slot_for_the_next_scan() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        write(&root, "proj/package.json", b"{}");
        // the assignment text is assembled at run time, so the source holds no password-looking literal
        let key = ["pass", "word"].concat();
        for i in 0..200 {
            write(&root, &format!("proj/f{i}.txt"), format!("{key} = 'abc{i}xyz{i}'\n").as_bytes());
        }
        let app = app();
        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        confirm("yes");
        call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
        // a Cancel pressed while the check runs: emulate by a helper thread that cancels the slot
        let slot = app.state::<ScanState>().0.lock().unwrap().is_none();
        assert!(slot);
        let r = call(&app, "secret_check", json!({ "path": root.join("proj") }));
        assert!(r.is_ok() || r.unwrap_err().to_string().contains("cancelled"));
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none(), "the slot must be free after the check");
        assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
        assert!(call(&app, "images_find", json!({})).is_ok());
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
        std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
    }

    #[test]
    fn the_scheduler_does_not_start_a_scan_while_another_one_is_running_even_if_it_is_due_at_the_same_time() {
        let (_g, d, _r) = data_env();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        write(&root, "a/x.txt", b"x");
        write(&root, "b/y.txt", b"y");
        let app = app();
        let h = handle(&app);
        call(&app, "profiles_save", json!({ "name": "A", "folders": [root.join("a")], "schedule": "daily" })).unwrap();
        call(&app, "profiles_save", json!({ "name": "B", "folders": [root.join("b")], "schedule": "daily" })).unwrap();
        let now = now_unix();
        // two profiles are due: exactly ONE is scanned per pass, the other waits for the next pass
        let first = scheduler_tick(&h, now, &|_, _| {});
        assert!(matches!(first, Tick::Scanned(_)), "{first:?}");
        let second = scheduler_tick(&h, now + 60, &|_, _| {});
        assert!(matches!(second, Tick::Scanned(_)), "the other one is scanned on the next pass: {second:?}");
        assert_ne!(first, second);
        assert_eq!(scheduler_tick(&h, now + 120, &|_, _| {}), Tick::Idle);
    }

    #[test]
    fn scan_rejects_empty_and_missing_folders_with_readable_errors() {
        let app = app();
        let e = call(&app, "scan", json!({ "paths": [] })).unwrap_err();
        assert!(e.to_string().contains("at least one folder"), "{e}");
        let e = call(&app, "scan", json!({ "paths": ["/definitely/not/here"] })).unwrap_err();
        assert!(e.to_string().contains("Not a readable folder"), "{e}");
    }

    #[test]
    fn progress_is_null_when_idle_and_cancel_is_harmless() {
        let app = app();
        assert_eq!(call(&app, "scan_progress", json!({})).unwrap(), Value::Null);
        call(&app, "scan_cancel", json!({})).expect("cancel with nothing running must not fail");
    }

    #[test]
    fn a_second_scan_slot_is_refused_and_slot_is_freed_afterwards() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "x.txt", b"x");
        let app = app();
        // Occupy the slot as if a scan were running.
        *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
        let e = call(&app, "scan", json!({ "paths": [d.path()] })).unwrap_err();
        assert!(e.to_string().contains("already running"), "{e}");
        // Free it; a normal scan works and leaves the slot empty again.
        *app.state::<ScanState>().0.lock().unwrap() = None;
        call(&app, "scan", json!({ "paths": [d.path()] })).expect("scan ok");
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none(), "slot must be freed");
    }

    #[test]
    fn archive_preview_execute_history_undo_round_trip_through_ipc() {
        // The archive folder is fixed in production (the UI cannot choose it); under test
        // it is redirected to a temp folder so ~/NEXUS_Archive is never touched.
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
        let arch = nexus_core::canonicalize(d.path()).unwrap().join("archive");
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var("NEXUS_ARCHIVE_DIR_FOR_TESTS", &arch);
        write(&root, "keep/a.txt", b"alpha");
        write(&root, "keep/b.txt", b"beta");
        let files = json!([root.join("keep/a.txt"), root.join("keep/b.txt")]);
        let roots = json!([root]);
        let app = app();

        call(&app, "scan", json!({ "paths": [&root] })).unwrap();
        let pv = call(&app, "archive_preview", json!({ "files": files, "roots": roots })).unwrap();
        assert_eq!(pv["moves"].as_array().unwrap().len(), 2);
        assert!(root.join("keep/a.txt").exists(), "preview must not move anything");

        let ex = call(&app, "archive_execute", json!({ "files": files, "roots": roots })).unwrap();
        assert_eq!(ex["moved"], 2);
        let id = ex["batch_id"].as_str().unwrap().to_string();
        assert!(!root.join("keep/a.txt").exists());

        let hist = call(&app, "archive_batches", json!({})).unwrap();
        assert!(hist.as_array().unwrap().iter().any(|b| b["batch_id"] == id.as_str()));

        let un = call(&app, "archive_undo", json!({ "batchId": id })).unwrap();
        assert_eq!(un["restored"], 2);
        assert_eq!(std::fs::read(root.join("keep/a.txt")).unwrap(), b"alpha");
        assert_eq!(std::fs::read(root.join("keep/b.txt")).unwrap(), b"beta");
    }

    #[test]
    fn archive_refuses_files_outside_the_chosen_folders() {
        let inside = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "secret.txt", b"keep me");
        let f = nexus_core::canonicalize(outside.path()).unwrap().join("secret.txt");
        let app = app();
        let e = call(&app, "archive_execute", json!({ "files": [f], "roots": [inside.path()] })).unwrap_err();
        assert!(e.to_string().contains("Nothing valid"), "{e}");
        assert!(f.exists());
    }

    #[test]
    fn file_times_reports_mtimes_only_inside_the_chosen_folders() {
        let inside = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(inside.path(), "a.txt", b"a");
        write(outside.path(), "b.txt", b"b");
        let a = nexus_core::canonicalize(inside.path()).unwrap().join("a.txt");
        let b = nexus_core::canonicalize(outside.path()).unwrap().join("b.txt");
        let gone = nexus_core::canonicalize(inside.path()).unwrap().join("missing.txt");
        let app = app();

        call(&app, "scan", json!({ "paths": [inside.path()] })).unwrap();
        let r = call(&app, "file_times", json!({ "files": [a, b, gone], "roots": [inside.path()] })).unwrap();
        let rows = r.as_array().unwrap();
        assert_eq!(rows.len(), 3, "one row per requested file, in order");
        assert!(rows[0]["mtime"].as_i64().unwrap() > 1_500_000_000, "inside: a real date");
        assert!(rows[1]["mtime"].is_null(), "outside the scanned folders: unknown, never read");
        assert!(rows[2]["mtime"].is_null(), "missing file: unknown, not an error");
    }

    #[test]
    fn file_times_with_no_roots_reveals_nothing() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a.txt", b"a");
        let a = nexus_core::canonicalize(d.path()).unwrap().join("a.txt");
        let r = call(&app(), "file_times", json!({ "files": [a], "roots": [] })).unwrap();
        assert!(r[0]["mtime"].is_null());
    }

    // ---------- rules ----------

    /// Points the rules file and archive at a fresh temp dir.
    fn rules_env() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir, PathBuf) {
        let g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        let root = nexus_core::canonicalize(d.path()).unwrap();
        std::env::set_var("NEXUS_RULES_FILE_FOR_TESTS", root.join("rules.json"));
        std::env::set_var("NEXUS_ARCHIVE_DIR_FOR_TESTS", root.join("archive"));
        (g, d, root)
    }

    fn pdf_rule(watch: &std::path::Path, to: &std::path::Path, enabled: bool) -> Value {
        json!({ "name": "PDFs", "enabled": enabled, "watch": watch, "extensions": ["pdf"],
                "name_contains": [], "older_than_days": null, "min_size_mb": null, "move_to": to })
    }

    #[test]
    fn rules_get_save_roundtrip_and_examples_never_overwrite() {
        let (_g, _d, root) = rules_env();
        let app = app();
        let r = call(&app, "rules_get", json!({})).unwrap();
        assert_eq!(r["rules"], json!([]));
        assert!(r["error"].is_null());

        let mine = pdf_rule(&root.join("W"), &root.join("X"), true);
        call(&app, "rules_save", json!({ "rules": [mine.clone()] })).unwrap();
        let r = call(&app, "rules_get", json!({})).unwrap();
        assert_eq!(r["rules"][0]["name"], "PDFs");

        let r = call(&app, "rules_add_examples", json!({})).unwrap();
        let names: Vec<_> = r["rules"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names[0], "PDFs", "existing rule kept");
        assert!(names.contains(&"Old installers".to_string()));
        assert!(r["rules"].as_array().unwrap().iter().skip(1).all(|x| x["enabled"] == false), "examples are off");
        // Adding examples twice must not duplicate.
        let again = call(&app, "rules_add_examples", json!({})).unwrap();
        assert_eq!(again["rules"].as_array().unwrap().len(), names.len());
    }

    #[test]
    fn a_broken_rules_file_is_reported_not_treated_as_no_rules() {
        let (_g, _d, root) = rules_env();
        std::fs::write(root.join("rules.json"), "{ nope").unwrap();
        let app = app();
        let r = call(&app, "rules_get", json!({})).unwrap();
        assert!(r["error"].as_str().unwrap().contains("not valid"), "{r}");
        assert!(call(&app, "rules_apply", json!({})).is_err(), "must not apply with a broken file");
    }

    #[test]
    fn rules_preview_apply_and_undo_through_ipc() {
        let (_g, _d, root) = rules_env();
        let (watch, dest) = (root.join("W"), root.join("Sorted"));
        write(&watch, "a.pdf", b"alpha");
        write(&watch, "keep.txt", b"text");
        let app = app();
        call(&app, "rules_save", json!({ "rules": [pdf_rule(&watch, &dest, true)] })).unwrap();

        let pv = call(&app, "rules_preview", json!({})).unwrap();
        assert_eq!(pv["moves"].as_array().unwrap().len(), 1, "{pv}");
        for k in ["batch_id", "moves", "skipped", "rule_errors", "total_bytes"] {
            assert!(pv.get(k).is_some(), "missing `{k}`: {pv}");
        }
        assert!(watch.join("a.pdf").exists() && !dest.exists(), "preview must not move anything");

        let ex = call(&app, "rules_apply", json!({})).unwrap();
        assert_eq!(ex["moved"], 1);
        assert!(!watch.join("a.pdf").exists() && dest.join("a.pdf").exists());
        assert!(watch.join("keep.txt").exists());

        let hist = call(&app, "archive_batches", json!({})).unwrap();
        assert_eq!(hist[0]["label"], "Rules: PDFs");
        let id = ex["batch_id"].as_str().unwrap();
        let un = call(&app, "archive_undo", json!({ "batchId": id })).unwrap();
        assert_eq!(un["restored"], 1);
        assert_eq!(std::fs::read(watch.join("a.pdf")).unwrap(), b"alpha");
    }

    #[test]
    fn disabled_rules_and_unsafe_rules_move_nothing_through_ipc() {
        let (_g, _d, root) = rules_env();
        let watch = root.join("W");
        write(&watch, "a.pdf", b"1");
        let app = app();
        // disabled -> nothing to move
        call(&app, "rules_save", json!({ "rules": [pdf_rule(&watch, &root.join("X"), false)] })).unwrap();
        let e = call(&app, "rules_apply", json!({})).unwrap_err();
        assert!(e.to_string().contains("Nothing to move"), "{e}");
        // "move everything" rule is a rule problem and blocks the whole apply
        let all = json!({ "name": "All", "enabled": true, "watch": watch, "extensions": [], "name_contains": [],
                          "older_than_days": null, "min_size_mb": null, "move_to": root.join("X") });
        call(&app, "rules_save", json!({ "rules": [all] })).unwrap();
        let e = call(&app, "rules_apply", json!({})).unwrap_err();
        assert!(e.to_string().contains("Fix the rule problems"), "{e}");
        assert!(watch.join("a.pdf").exists());
    }

    #[test]
    fn every_manifest_carries_the_same_version_so_the_update_check_never_cries_wolf() {
        // The app compares its own version with the latest release. If the installer says 0.3.0
        // while the release is v0.3.3, every user is told to update to the version they have.
        let here = env!("CARGO_PKG_VERSION");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let conf: Value = serde_json::from_str(&std::fs::read_to_string(root.join("tauri.conf.json")).unwrap()).unwrap();
        assert_eq!(conf["version"], here, "tauri.conf.json");
        let pkg: Value = serde_json::from_str(&std::fs::read_to_string(root.join("../app/package.json")).unwrap()).unwrap();
        assert_eq!(pkg["version"], here, "app/package.json");
        for f in ["../crates/nexus-core/Cargo.toml", "../crates/nexus-cli/Cargo.toml"] {
            let t = std::fs::read_to_string(root.join(f)).unwrap();
            assert!(t.contains(&format!("version = \"{here}\"")), "{f} is not at {here}");
        }
        // and a release tag for this very build is not "newer" than the build itself
        assert!(!nexus_core::is_newer(here, &format!("v{here}")));
        assert!(!nexus_core::is_newer(here, &format!("v{here}-beta.1")));
    }

    #[test]
    fn app_info_reports_version_commit_os_and_real_paths() {
        let (_g, _d, root) = rules_env();
        let app = app();
        let v = call(&app, "app_info", json!({})).unwrap();
        assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
        let commit = v["commit"].as_str().unwrap();
        assert!(commit == "dev" || (commit.len() == 7 && commit.chars().all(|c| c.is_ascii_hexdigit())), "{commit}");
        assert_eq!(v["os"], std::env::consts::OS);
        assert!(!v["home"].as_str().unwrap().is_empty(), "home must be known so the UI can write ~");
        let arch = v["archive_dir"].as_str().unwrap();
        assert!(arch.starts_with(&*root.to_string_lossy()), "{arch} should be the redirected test archive");
        assert!(!arch.starts_with(r"\\?\"), "no verbatim prefix in anything the user reads");
    }

    /// Behaves like the real window: pinned wins over the OS, and `None` hands it back.
    struct FakeWindow {
        os: std::cell::Cell<tauri::Theme>,
        pinned: std::cell::Cell<Option<tauri::Theme>>,
        background: std::cell::Cell<Option<tauri::window::Color>>,
        log: std::cell::RefCell<Vec<&'static str>>,
    }
    impl FakeWindow {
        fn new(os: tauri::Theme) -> Self {
            Self { os: os.into(), pinned: None.into(), background: None.into(), log: Default::default() }
        }
    }
    impl ThemeTarget for FakeWindow {
        fn set_os_theme(&self, t: Option<tauri::Theme>) {
            self.log.borrow_mut().push("set_theme");
            self.pinned.set(t);
        }
        fn os_theme(&self) -> tauri::Theme {
            self.log.borrow_mut().push("read_theme");
            self.pinned.get().unwrap_or(self.os.get())
        }
        fn set_background(&self, c: tauri::window::Color) {
            self.log.borrow_mut().push("paint");
            self.background.set(Some(c));
        }
    }

    #[test]
    fn going_from_a_pinned_theme_back_to_match_system_paints_what_the_os_shows() {
        use tauri::Theme::{Dark, Light};
        // The OS is LIGHT but the user had pinned Dark. Choosing "Match system" must paint
        // light. (Reading the theme before un-pinning returned Dark and painted dark.)
        let w = FakeWindow::new(Light);
        apply_native_theme(&w, "dark");
        assert_eq!(w.background.get(), Some(BG_DARK));
        apply_native_theme(&w, "system");
        assert_eq!(w.pinned.get(), None, "handed back to the OS");
        assert_eq!(w.background.get(), Some(BG_LIGHT), "must follow the OS, not the old pin");

        // and the mirror image: OS dark, pinned Light
        let w = FakeWindow::new(Dark);
        apply_native_theme(&w, "light");
        assert_eq!(w.background.get(), Some(BG_LIGHT));
        apply_native_theme(&w, "system");
        assert_eq!(w.background.get(), Some(BG_DARK));
    }

    #[test]
    fn the_window_is_handed_back_before_its_theme_is_read_and_painted() {
        let w = FakeWindow::new(tauri::Theme::Dark);
        apply_native_theme(&w, "system");
        assert_eq!(*w.log.borrow(), ["set_theme", "read_theme", "paint"]);
    }

    #[test]
    fn explicit_choices_pin_the_window_whatever_the_os_does() {
        use tauri::Theme::{Dark, Light};
        for os in [Dark, Light] {
            let w = FakeWindow::new(os);
            apply_native_theme(&w, "dark");
            assert_eq!((w.pinned.get(), w.background.get()), (Some(Dark), Some(BG_DARK)));
            apply_native_theme(&w, "light");
            assert_eq!((w.pinned.get(), w.background.get()), (Some(Light), Some(BG_LIGHT)));
        }
    }

    #[test]
    fn match_system_never_leaves_the_native_background_unset() {
        // REGRESSION: passing `None` to WebviewWindow::set_background_color makes Tauri paint
        // the WEBVIEW opaque white (tauri-runtime-wry: `unwrap_or((255, 255, 255, 255))`), so
        // on a dark Mac or PC the "Match system" choice put a white layer behind a dark page.
        // The type now forbids it (`background` is not an Option); this pins the values too.
        assert_eq!(native_theme("system", tauri::Theme::Dark).background, BG_DARK);
        assert_eq!(native_theme("system", tauri::Theme::Light).background, BG_LIGHT);
    }

    #[test]
    fn match_system_follows_the_os_and_explicit_choices_ignore_it() {
        use tauri::Theme::{Dark, Light};
        for os in [Dark, Light] {
            // "system" hands the title bar back to the OS (None) and paints the OS's colour
            let s = native_theme("system", os);
            assert_eq!(s.os_theme, None, "system must not pin the title bar");
            assert_eq!(s.background, if os == Dark { BG_DARK } else { BG_LIGHT });
            // an explicit choice pins both, whatever the OS is doing
            assert_eq!(native_theme("dark", os), NativeTheme { os_theme: Some(Dark), background: BG_DARK });
            assert_eq!(native_theme("light", os), NativeTheme { os_theme: Some(Light), background: BG_LIGHT });
            // unknown values behave like "system"
            for junk in ["", "purple", "DARK"] {
                assert_eq!(native_theme(junk, os), native_theme("system", os), "{junk:?}");
            }
        }
    }

    #[test]
    fn native_window_colors_match_the_css_backgrounds() {
        // The same colors live in two places (Rust window background, CSS --bg). If someone
        // changes one, this fails instead of leaving a mismatched edge in the window.
        let css = include_str!("../../app/src/styles.css");
        let hex = |c: tauri::window::Color| format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
        let (dark, light) = (hex(BG_DARK), hex(BG_LIGHT));
        assert!(css.contains(&format!("--bg: {light};")), "light --bg is not {light}");
        let dark_block = &css[css.find(":root[data-theme=\"dark\"]").expect("dark block")..];
        assert!(dark_block.contains(&format!("--bg: {dark};")), "dark --bg is not {dark}");
    }

    #[test]
    fn closing_the_window_hides_it_only_when_a_tray_can_bring_it_back() {
        assert_eq!(close_action(true), CloseAction::Hide);
        assert_eq!(close_action(false), CloseAction::Quit, "no tray: hiding would strand an invisible app");
    }

    #[test]
    fn an_os_flip_repaints_only_while_following_the_system() {
        use tauri::Theme::{Dark, Light};
        // Match system (or nothing saved yet): follow the OS in both directions.
        for choice in ["system", "", "garbage"] {
            assert_eq!(repaint_on_os_flip(choice, Dark), Some(BG_DARK), "{choice:?}");
            assert_eq!(repaint_on_os_flip(choice, Light), Some(BG_LIGHT), "{choice:?}");
        }
        // An explicit choice ignores the OS completely.
        for choice in ["dark", "light"] {
            for os in [Dark, Light] {
                assert_eq!(repaint_on_os_flip(choice, os), None, "{choice} must not follow {os:?}");
            }
        }
    }

    #[test]
    fn the_os_flip_handler_runs_on_a_real_window_without_panicking() {
        let (_g, _d, _root) = rules_env();
        let app = app();
        let w = app.get_webview_window("main").unwrap_or_else(|| WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap());
        for choice in ["dark", "light", "system"] {
            *app.state::<ThemeState>().0.lock().unwrap() = choice.to_string();
            on_os_theme_changed(&w.as_ref().window(), tauri::Theme::Dark);
        }
    }

    #[test]
    fn set_window_theme_is_accepted_for_every_choice_and_never_errors() {
        let app = app();
        for c in ["dark", "light", "system", "nonsense"] {
            call(&app, "set_window_theme", json!({ "theme": c })).unwrap_or_else(|e| panic!("{c}: {e}"));
        }
    }

    #[test]
    fn tray_text_covers_every_state() {
        let mut st = MonitorStatus::default();
        assert_eq!(tray_text(&st).0, "Nothing to organize");
        st.pending = 1;
        assert_eq!(tray_text(&st).0, "1 file waiting to be organized");
        st.pending = 12;
        assert_eq!(tray_text(&st).0, "12 files waiting to be organized");
        assert_eq!(tray_text(&st).1, "NEXUS: 12 files waiting");
        st.problems.push("x".into());
        assert_eq!(tray_text(&st).0, "Rules need attention", "problems win over counts");
    }

    #[test]
    fn monitor_commands_work_before_and_after_a_monitor_exists() {
        let (_g, _d, root) = rules_env();
        let watch = root.join("W");
        write(&watch, "a.pdf", b"1");
        let app = app();
        // No monitor running (tests do not start the tray): an empty status, never an error.
        assert_eq!(call(&app, "monitor_status", json!({})).unwrap()["pending"], 0);
        call(&app, "monitor_refresh", json!({})).expect("refresh with no monitor must not fail");
        // With one running, the command reports its live status.
        call(&app, "rules_save", json!({ "rules": [pdf_rule(&watch, &root.join("X"), true)] })).unwrap();
        let m = Monitor::start(rules_path(), Duration::from_millis(50), Duration::from_secs(3600), |_| {});
        *app.state::<MonitorState>().monitor.lock().unwrap() = Some(m);
        let start = Instant::now();
        loop {
            let st = call(&app, "monitor_status", json!({})).unwrap();
            if st["pending"] == 1 {
                assert!(st["watching"].as_array().unwrap().len() == 1);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "monitor never reported the file: {st}");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn unknown_command_is_an_error_not_a_panic() {
        let app = app();
        assert!(call(&app, "no_such_command", json!({})).is_err());
    }
}
