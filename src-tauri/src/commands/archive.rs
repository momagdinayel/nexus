use crate::prelude::*;

pub(crate) fn to_paths(v: Vec<String>) -> Vec<PathBuf> {
    v.into_iter().map(PathBuf::from).collect()
}

/// The folders the page names, kept only where they lie inside a folder of the LAST scan. The page
/// is not trusted: it cannot widen what NEXUS may touch by sending a bigger folder (or `/`), and
/// with no scan nothing is allowed at all.
pub(crate) fn trusted_roots(claimed: Vec<String>, last: &LastScan) -> Vec<PathBuf> {
    let Ok(d) = last_scan(last) else { return Vec::new() };
    to_paths(claimed)
        .into_iter()
        .filter_map(|r| nexus_core::canonicalize(&r).ok())
        .filter(|c| d.roots.iter().any(|s| nexus_core::platform::path_starts_with(c, s)))
        .collect()
}

/// Preview only: touches nothing.
#[tauri::command]
pub(crate) fn archive_preview(files: Vec<String>, roots: Vec<String>, last: tauri::State<'_, LastScan>) -> Result<ArchivePlan, String> {
    let roots = trusted_roots(roots, &last);
    Ok(plan_archive_protected(&to_paths(files), &roots, &archive_root(), &try_load_protected(&protected_path())?))
}

/// Re-plans from scratch (never trusts a plan sent back from the UI), then moves.
#[tauri::command]
pub(crate) async fn archive_execute(files: Vec<String>, roots: Vec<String>, last: tauri::State<'_, LastScan>) -> Result<ExecResult, String> {
    let roots = trusted_roots(roots, &last);
    tauri::async_runtime::spawn_blocking(move || {
        let archive = archive_root();
        let plan = plan_archive_protected(&to_paths(files), &roots, &archive, &try_load_protected(&protected_path())?);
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
pub(crate) struct HomeSummary {
    pub(crate) archive: ArchiveSummary,
    /// The archive folder, so Home can offer to show it.
    pub(crate) archive_dir: PathBuf,
    pub(crate) pending_files: usize,
    pub(crate) pending_bytes: u64,
    /// Folders being watched by enabled rules.
    pub(crate) watching: usize,
    pub(crate) problems: Vec<String>,
}

#[tauri::command]
pub(crate) async fn home_summary(state: tauri::State<'_, MonitorState>) -> Result<HomeSummary, String> {
    let m = state.monitor.lock_ok().as_ref().map(|m| m.status()).unwrap_or_default();
    let dir = archive_root();
    let d2 = dir.clone();
    let archive = tauri::async_runtime::spawn_blocking(move || archive_summary(&d2)).await.map_err(|e| e.to_string())?;
    Ok(HomeSummary { archive, archive_dir: dir, pending_files: m.pending, pending_bytes: m.pending_bytes, watching: m.watching.len(), problems: m.problems })
}

#[tauri::command]
pub(crate) fn archive_batches() -> Vec<Journal> {
    list_batches(&archive_root())
}

#[tauri::command(async)]
pub(crate) fn archive_undo(batch_id: String) -> Result<UndoResult, String> {
    undo_batch(&archive_root(), &batch_id)
}

#[derive(Serialize)]
pub(crate) struct FileTime {
    pub(crate) path: String,
    /// Modified time (unix seconds); None if unreadable or outside the scanned folders.
    pub(crate) mtime: Option<i64>,
}

/// Modified times for files inside the scanned folders. Metadata only: contents are never
/// read, and anything outside `roots` is reported as unknown.
#[tauri::command]
pub(crate) async fn file_times(files: Vec<String>, roots: Vec<String>, last: tauri::State<'_, LastScan>) -> Result<Vec<FileTime>, String> {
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
pub(crate) fn is_plain_path(s: &str) -> bool {
    !s.is_empty() && s.len() < 32_768 && !s.chars().any(|c| c.is_control() || c == '"') && std::path::Path::new(s).is_absolute()
}

/// Show a file in Finder (reveal, never open or run it).
#[tauri::command]
pub(crate) fn reveal_in_finder(path: String) -> Result<(), String> {
    if !is_plain_path(&path) {
        return Err("That is not a path NEXUS can show.".into());
    }
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err("File no longer exists.".into());
    }
    reveal_in_file_manager(&p).map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn archive_overview_get() -> Result<Vec<BatchInfo>, String> {
    let dir = archive_root();
    tauri::async_runtime::spawn_blocking(move || archive_overview(&dir)).await.map_err(|e| e.to_string())
}

/// "Where did my file go?" Searches the undo journals only; no archived file is opened.
#[tauri::command]
pub(crate) async fn archive_find(query: String, limit: Option<usize>) -> Result<Vec<ArchivedHit>, String> {
    let dir = archive_root();
    tauri::async_runtime::spawn_blocking(move || search_archived(&dir, &query, limit.unwrap_or(50))).await.map_err(|e| e.to_string())
}

/// Restore one file of a batch (the original path must be one the batch's journal recorded).
#[tauri::command(async)]
pub(crate) fn archive_undo_file(batch_id: String, original: String) -> Result<UndoResult, String> {
    undo_file(&archive_root(), &batch_id, &PathBuf::from(original))
}
