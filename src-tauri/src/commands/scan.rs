use crate::prelude::*;

#[derive(Serialize)]
pub(crate) struct ScanReport {
    pub(crate) files_scanned: usize,
    /// Folders the scan could not read. Shown to the user: an incomplete scan must not look whole.
    pub(crate) skipped: Vec<Skipped>,
    pub(crate) walk_ms: u128,
    pub(crate) hash_ms: u128,
    pub(crate) duplicates: DupeReport,
    pub(crate) duplicate_folders: Vec<FolderPair>,
    /// Folders actually scanned; the archive command only accepts files inside these.
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) similar: Vec<SimilarGroup>,
    pub(crate) projects: Vec<ProjectCard>,
    /// Same project folder name in more than one place (a hint to look, not a claim).
    pub(crate) repeated_projects: Vec<RepeatedProject>,
    pub(crate) secret_name_warnings: Vec<SecretWarning>,
    /// What changed since the last scan of the same folders (empty the first time).
    pub(crate) changes: ChangeReport,
    /// Where the space is, biggest first.
    pub(crate) biggest_folders: Vec<FolderSize>,
    pub(crate) disk: DiskStatus,
    /// Files inside protected folders that the scan did not list.
    pub(crate) protected_left_out: usize,
}

/// A project plus what the Project Hub shows about it. Branch and remote are read from `.git`
/// files (no program is run); the last-modified time ignores build output and dependencies.
#[derive(Serialize)]
pub(crate) struct ProjectCard {
    #[serde(flatten)]
    pub(crate) project: Project,
    pub(crate) branch: Option<String>,
    pub(crate) detached: bool,
    pub(crate) remote: Option<String>,
    /// Unix seconds of the newest change to the project's own files.
    pub(crate) last_modified: Option<i64>,
}

/// Check and clean the folders a scan was asked for. The interface is not trusted to name
/// arbitrary locations.
pub(crate) fn canonical_roots(paths: &[String]) -> Result<Vec<PathBuf>, String> {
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
pub(crate) fn run_scan(roots: Vec<PathBuf>, ctl: &Arc<ScanControl>) -> Result<(ScanReport, ScanData), String> {
    let mut cache = HashCache::open(&cache_path()).unwrap_or_else(|_| HashCache::memory());

    let t = Instant::now();
    let mut w = walk_with(&roots, &ScanOptions::default(), ctl).map_err(|_| "cancelled".to_string())?;
    // Folders the user marked "leave alone" are not listed, searched, compared or offered for archiving.
    let left_out = try_load_protected(&protected_path())?.filter_walk(&mut w);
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
    record_history(&history_file(&data_root(), &roots), ScanRecord { taken_at: now, files: snap.files, bytes: snap.bytes, wasted }, w.skipped.is_empty());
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
        similar: {
            let mut s = find_similar(&w.files);
            let near = find_near_names(&w.files, &s);
            s.extend(near);
            s
        },
        projects,
        repeated_projects,
        secret_name_warnings: find_secret_names(&w.files),
        changes,
        biggest_folders: biggest,
        disk,
        protected_left_out: left_out,
    };
    let data = ScanData {
        projects: report.projects.iter().map(|p| p.project.clone()).collect(),
        files: w.files,
        roots,
        groups: report.duplicates.groups.clone(),
        biggest: report.biggest_folders.clone(),
        taken_at: now,
    };
    Ok((report, data))
}

/// Run one scan in the single scan slot and remember its result for search, recent files and the
/// project checks. Used by the Scan button, a profile's scan and the scheduler.
pub(crate) async fn scan_into_state(roots: Vec<PathBuf>, scan_state: &ScanState, known: &KnownProjects, last: &LastScan) -> Result<ScanReport, String> {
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
pub(crate) async fn scan(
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
pub(crate) fn project_open(path: String, opener: String, known: tauri::State<'_, KnownProjects>) -> Result<(), String> {
    let opener = parse_opener(&opener).ok_or_else(|| "Unknown way of opening a project.".to_string())?;
    let project = known_project(&known, &path)?;
    run_open(&plan_open(opener, &project, std::env::consts::OS))
}

/// Count uncommitted changes of a project from the last scan. Runs a guarded, read-only
/// `git status`, only when asked.
#[tauri::command]
pub(crate) async fn project_changes(path: String, known: tauri::State<'_, KnownProjects>) -> Result<Changes, String> {
    let project = known_project(&known, &path)?;
    tauri::async_runtime::spawn_blocking(move || check_changes(&project)).await.map_err(|e| e.to_string())?
}

/// Latest counters of the running scan (cheap; the UI polls this).
#[tauri::command]
pub(crate) fn scan_progress(state: tauri::State<'_, ScanState>) -> Option<Progress> {
    state.0.lock_ok().as_ref().map(|c| c.snapshot())
}

/// Ask the running scan to stop. Safe to call when nothing is running.
#[tauri::command]
pub(crate) fn scan_cancel(state: tauri::State<'_, ScanState>) {
    if let Some(c) = state.0.lock_ok().as_ref() {
        c.cancel();
    }
}
