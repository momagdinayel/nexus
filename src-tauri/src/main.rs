#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nexus_core::*;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{Emitter, Manager};
use std::time::{Duration, Instant};

/// The scan currently running (at most one). Shared with the progress/cancel commands.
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
    let known = state.0.lock().unwrap();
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
    projects: Vec<Project>,
}

fn last_scan(state: &LastScan) -> Result<Arc<ScanData>, String> {
    state.0.lock().unwrap().clone().ok_or_else(|| "Scan some folders first.".to_string())
}

/// A file that the last scan found, matched by path (either spelling on Windows).
fn known_file<'a>(d: &'a ScanData, path: &str) -> Option<&'a FileEntry> {
    let want = nexus_core::platform::comparable(&PathBuf::from(path));
    d.files.iter().find(|f| nexus_core::platform::comparable(&f.path) == want)
}

/// NEXUS's own data folder (pins, scan records). Tests point this at a temp folder.
fn data_root() -> PathBuf {
    if let Some(p) = std::env::var_os("NEXUS_DATA_DIR_FOR_TESTS").filter(|_| cfg!(test)) {
        return PathBuf::from(p);
    }
    data_dir()
}

fn cache_path() -> PathBuf {
    default_cache_path()
}

/// Read-only scan of folders the user picked. Paths are re-validated here:
/// the UI is not trusted to name arbitrary locations.
#[tauri::command]
async fn scan(
    paths: Vec<String>,
    state: tauri::State<'_, ScanState>,
    known: tauri::State<'_, KnownProjects>,
    last: tauri::State<'_, LastScan>,
) -> Result<ScanReport, String> {
    if paths.is_empty() {
        return Err("Choose at least one folder to scan.".into());
    }
    let mut roots = Vec::new();
    for p in &paths {
        let c = nexus_core::canonicalize(&PathBuf::from(p))
            .map_err(|_| format!("Not a readable folder: {p}"))?;
        if !c.is_dir() {
            return Err(format!("Not a folder: {p}"));
        }
        roots.push(c);
    }

    // One scan at a time: a second click must not start a competing scan.
    let ctl = Arc::new(ScanControl::new());
    {
        let mut slot = state.0.lock().unwrap();
        if slot.is_some() {
            return Err("A scan is already running.".into());
        }
        *slot = Some(Arc::clone(&ctl));
    }

    let ctl2 = Arc::clone(&ctl);
    let result = tauri::async_runtime::spawn_blocking(move || -> Result<(ScanReport, ScanData), String> {
        let mut cache = HashCache::open(&cache_path()).unwrap_or_else(|_| HashCache::memory());

        let t = Instant::now();
        let w = walk_with(&roots, &ScanOptions::default(), &ctl2).map_err(|_| "cancelled".to_string())?;
        let walk_ms = t.elapsed().as_millis();

        let t = Instant::now();
        let duplicates = match find_duplicates_with(&w.files, &mut cache, 1, &ctl2) {
            Ok(d) => d,
            Err(_) => {
                let _ = cache.flush(); // keep the hashes already computed
                return Err("cancelled".to_string());
            }
        };
        let hash_ms = t.elapsed().as_millis();

        ctl2.set_phase(Phase::Analyzing);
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
        // A scan that cannot read or write the record still works; it just has nothing to compare.
        let wasted: u64 = duplicates.groups.iter().filter(|g| !g.noise).fold(0u64, |a, g| a.saturating_add(g.wasted_bytes));
        let now = now_unix();
        let snap = take_snapshot(&w.files, &roots, wasted, now);
        let snap_file = snapshot_file(&data_root(), &roots);
        let changes = diff_snapshots(load_snapshot(&snap_file).as_ref(), &snap);
        let _ = save_snapshot(&snap_file, &snap);
        let disk = disk_status(&roots[0]);
        let biggest = biggest_folders(&w.files, &roots, 10);

        ctl2.set_phase(Phase::Done);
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
        let data = ScanData {
            projects: report.projects.iter().map(|p| p.project.clone()).collect(),
            files: w.files,
        };
        Ok((report, data))
    })
    .await;

    // Always free the slot, even if the worker panicked.
    *state.0.lock().unwrap() = None;
    let (report, data) = result.map_err(|e| e.to_string())??;
    *known.0.lock().unwrap() = report.projects.iter().map(|p| p.project.path.clone()).collect();
    *last.0.lock().unwrap() = Some(Arc::new(data));
    Ok(report)
}

/// Open a project from the last scan in an editor / terminal / file manager. The UI names one of
/// four fixed openers; it never supplies a program or flags.
#[tauri::command]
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
    tauri::async_runtime::spawn_blocking(move || check_changes(&project))
        .await
        .map_err(|e| e.to_string())?
}

/// Latest counters of the running scan (cheap; the UI polls this).
#[tauri::command]
fn scan_progress(state: tauri::State<'_, ScanState>) -> Option<Progress> {
    state.0.lock().unwrap().as_ref().map(|c| c.snapshot())
}

/// Ask the running scan to stop. Safe to call when nothing is running.
#[tauri::command]
fn scan_cancel(state: tauri::State<'_, ScanState>) {
    if let Some(c) = state.0.lock().unwrap().as_ref() {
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

/// Preview only: touches nothing.
#[tauri::command]
fn archive_preview(files: Vec<String>, roots: Vec<String>) -> ArchivePlan {
    let roots: Vec<PathBuf> = to_paths(roots)
        .into_iter()
        .filter_map(|r| nexus_core::canonicalize(&r).ok())
        .collect();
    plan_archive(&to_paths(files), &roots, &archive_root())
}

/// Re-plans from scratch (never trusts a plan sent back from the UI), then moves.
#[tauri::command]
async fn archive_execute(files: Vec<String>, roots: Vec<String>) -> Result<ExecResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let roots: Vec<PathBuf> = to_paths(roots)
            .into_iter()
            .filter_map(|r| nexus_core::canonicalize(&r).ok())
            .collect();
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
    let m = state.monitor.lock().unwrap().as_ref().map(|m| m.status()).unwrap_or_default();
    let dir = archive_root();
    let d2 = dir.clone();
    let archive = tauri::async_runtime::spawn_blocking(move || archive_summary(&d2))
        .await
        .map_err(|e| e.to_string())?;
    Ok(HomeSummary {
        archive,
        archive_dir: dir,
        pending_files: m.pending,
        pending_bytes: m.pending_bytes,
        watching: m.watching.len(),
        problems: m.problems,
    })
}

#[tauri::command]
fn archive_batches() -> Vec<Journal> {
    list_batches(&archive_root())
}

#[tauri::command]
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
async fn file_times(files: Vec<String>, roots: Vec<String>) -> Result<Vec<FileTime>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let roots: Vec<PathBuf> = to_paths(roots)
            .into_iter()
            .filter_map(|r| nexus_core::canonicalize(&r).ok())
            .collect();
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

/// Show a file in Finder (reveal, never open or run it).
#[tauri::command]
fn reveal_in_finder(path: String) -> Result<(), String> {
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
#[tauri::command]
fn search(query: String, last: tauri::State<'_, LastScan>) -> Result<SearchResult, String> {
    let d = last_scan(&last)?;
    Ok(SearchResult {
        files: search_files(&d.files, &query, 30),
        projects: search_projects(&d.projects, &query, 8).into_iter().cloned().collect(),
    })
}

#[tauri::command]
fn recent(days: u32, last: tauri::State<'_, LastScan>) -> Result<Vec<Hit>, String> {
    let d = last_scan(&last)?;
    Ok(recent_files(&d.files, now_unix(), days.clamp(1, 365), 30))
}

/// Show a file the last scan found in the file manager (reveal; never opens or runs it).
#[tauri::command]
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
#[tauri::command]
fn pins_open(path: String) -> Result<(), String> {
    let p = load_pins(&pins_path());
    let want = nexus_core::platform::comparable(&PathBuf::from(&path));
    let found = p
        .paths
        .iter()
        .find(|x| nexus_core::platform::comparable(x) == want)
        .ok_or_else(|| "That folder is not pinned.".to_string())?;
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
            unusual: unusual_repos(&d.projects, &home_dir())
                .into_iter()
                .map(|(path, why)| UnusualRepo { path, why })
                .collect(),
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
    if tray_available { CloseAction::Hide } else { CloseAction::Quit }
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
fn set_window_theme<R: tauri::Runtime>(
    window: tauri::WebviewWindow<R>,
    state: tauri::State<'_, ThemeState>,
    theme: String,
) {
    *state.0.lock().unwrap() = theme.clone();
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
    let choice = app.state::<ThemeState>().0.lock().unwrap().clone();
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

/// The menu line for disk space, or None when there is nothing to say (all fine, or unreadable:
/// the menu never claims anything it does not know).
fn disk_tray_text(d: &DiskStatus) -> Option<(String, String)> {
    let gb = |b: u64| format!("{:.1} GB", b as f64 / (1024.0 * 1024.0 * 1024.0));
    match d.level {
        DiskLevel::Critical => Some((format!("Disk almost full: {} free", gb(d.free)), format!("NEXUS: disk almost full ({} free)", gb(d.free)))),
        DiskLevel::Low => Some((format!("Disk getting full: {} free", gb(d.free)), format!("NEXUS: disk getting full ({} free)", gb(d.free)))),
        DiskLevel::Ok | DiskLevel::Unknown => None,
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
    state.monitor.lock().unwrap().as_ref().map(|m| m.status()).unwrap_or_default()
}

/// Called by the UI after it saved rules or applied a plan, so the count updates at once.
#[tauri::command]
fn monitor_refresh(state: tauri::State<'_, MonitorState>) {
    if let Some(m) = state.monitor.lock().unwrap().as_ref() {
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
    let menu = Menu::with_items(
        app,
        &[&status_item, &disk_item, &PredefinedMenuItem::separator(app)?, &review, &open, &PredefinedMenuItem::separator(app)?, &quit],
    )?;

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
    let monitor = Monitor::start(
        rules_path(),
        Duration::from_millis(1500),
        Duration::from_secs(15 * 60),
        move |st| {
            let (line, tip) = tray_text(st);
            let _ = status_item2.set_text(line);
            let _ = tray2.set_tooltip(Some(tip));
            // macOS shows a short text next to the icon; nothing when there is nothing to do.
            #[cfg(target_os = "macos")]
            let _ = tray2.set_title(if st.pending > 0 && st.problems.is_empty() { Some(st.pending.to_string()) } else { None });
            let _ = h2.emit("nexus:monitor", st.clone());
        },
    );
    *handle.state::<MonitorState>().monitor.lock().unwrap() = Some(monitor);

    // Disk space: checked now and then every 10 minutes. The menu line is empty (and the item
    // hidden) while the disk is fine, so the menu shows a disk line only when it matters.
    let (disk_item2, tray3) = (disk_item.clone(), tray.clone());
    let _ = disk_item.set_enabled(false);
    std::thread::spawn(move || loop {
        let d = disk_status(&home_dir());
        match disk_tray_text(&d) {
            Some((line, _tip)) => {
                let _ = disk_item2.set_text(line);
            }
            None => {
                let _ = disk_item2.set_text("");
            }
        }
        let _ = &tray3;
        std::thread::sleep(Duration::from_secs(10 * 60));
    });
    Ok(())
}

/// Builds the app with every command registered. `main` and the tests share this, so
/// the tests exercise the same IPC surface the UI uses.
fn builder<R: tauri::Runtime>() -> tauri::Builder<R> {
    tauri::Builder::<R>::new()
        .manage(ScanState::default())
        .manage(KnownProjects::default())
        .manage(LastScan::default())
        .manage(MonitorState::default())
        .manage(ThemeState::default())
        .manage(TrayState::default())
        .invoke_handler(tauri::generate_handler![
            monitor_status, monitor_refresh, autostart_get, autostart_set, set_window_theme, app_info,
            scan, scan_progress, scan_cancel, project_open, project_changes, home_summary, search, recent, reveal_known, pins_get, pins_add_pick, pins_add_project, pins_remove, pins_open, hygiene, compare, packs_list, packs_add, downloads_tidyup_add, archive_overview_get, update_check, update_open_page, disk_now, pick_folders, archive_preview, archive_execute, archive_batches, archive_undo,
            reveal_in_finder, file_times, rules_get, rules_save, rules_add_examples, rules_preview, rules_apply
        ])
}

fn main() {
    builder::<tauri::Wry>()
        // A second launch (Dock click, login item, `open`) shows the running app instead.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, None)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--background"]),
        ))
        .setup(|app| {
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
    use tauri::{ipc::CallbackFn, Manager, WebviewWindowBuilder};

    /// Env vars are process-wide, so every test that sets one takes this lock.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn app() -> tauri::App<MockRuntime> {
        let b = mock_builder()
            .manage(ScanState::default())
            .manage(KnownProjects::default())
            .manage(LastScan::default())
            .manage(MonitorState::default())
            .manage(ThemeState::default())
            .invoke_handler(tauri::generate_handler![
                monitor_status, monitor_refresh, set_window_theme, app_info,
                project_open, project_changes, home_summary, search, recent, reveal_known, pins_get, pins_add_project, pins_remove, pins_open, hygiene, compare, packs_list, packs_add, downloads_tidyup_add, archive_overview_get, update_check, update_open_page, disk_now, scan, scan_progress, scan_cancel, archive_preview, archive_execute,
                archive_batches, archive_undo, reveal_in_finder, file_times, rules_get, rules_save,
                rules_add_examples, rules_preview, rules_apply
            ]);
        b.build(mock_context(noop_assets())).expect("build app")
    }

    fn call(app: &tauri::App<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
        let w = app.get_webview_window("main").unwrap_or_else(|| {
            WebviewWindowBuilder::new(app, "main", Default::default()).build().unwrap()
        });
        tauri::test::get_ipc_response(
            &w,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                // The app's own origin. On Windows (and Android) Tauri serves the frontend from
                // http://tauri.localhost; any other URL is treated as a remote page, which is
                // refused with "Plugin not found" and never reaches the app's commands.
                url: if cfg!(any(windows, target_os = "android")) {
                    "http://tauri.localhost"
                } else {
                    "tauri://localhost"
                }
                .parse()
                .unwrap(),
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
        for k in ["files_scanned", "walk_ms", "hash_ms", "duplicates", "duplicate_folders",
                  "roots", "similar", "projects", "secret_name_warnings"] {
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
        let e = call(
            &app,
            "archive_execute",
            json!({ "files": [f], "roots": [inside.path()] }),
        )
        .unwrap_err();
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

        let r = call(
            &app,
            "file_times",
            json!({ "files": [a, b, gone], "roots": [inside.path()] }),
        )
        .unwrap();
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
        let w = app.get_webview_window("main").unwrap_or_else(|| {
            WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap()
        });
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
    fn disk_menu_line_only_appears_when_the_disk_is_low_or_critical() {
        let g = 1024u64 * 1024 * 1024;
        let st = |free: u64, level| DiskStatus { total: 500 * g, free, level };
        assert_eq!(disk_tray_text(&st(200 * g, DiskLevel::Ok)), None);
        assert_eq!(disk_tray_text(&st(0, DiskLevel::Unknown)), None, "unknown is never reported as a problem or as fine");
        assert_eq!(disk_tray_text(&st(30 * g, DiskLevel::Low)).unwrap().0, "Disk getting full: 30.0 GB free");
        let c = disk_tray_text(&st(g, DiskLevel::Critical)).unwrap();
        assert_eq!(c.0, "Disk almost full: 1.0 GB free");
        assert!(c.1.contains("almost full"));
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
