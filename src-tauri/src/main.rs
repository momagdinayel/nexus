#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nexus_core::*;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Serialize)]
struct ScanReport {
    files_scanned: usize,
    walk_ms: u128,
    hash_ms: u128,
    duplicates: DupeReport,
    duplicate_folders: Vec<FolderPair>,
    /// Folders actually scanned; the archive command only accepts files inside these.
    roots: Vec<PathBuf>,
    similar: Vec<SimilarGroup>,
    projects: Vec<Project>,
    secret_name_warnings: Vec<SecretWarning>,
}

fn cache_path() -> PathBuf {
    default_cache_path()
}

/// Read-only scan of folders the user picked. Paths are re-validated here:
/// the UI is not trusted to name arbitrary locations.
#[tauri::command]
async fn scan(paths: Vec<String>) -> Result<ScanReport, String> {
    if paths.is_empty() {
        return Err("Choose at least one folder to scan.".into());
    }
    let mut roots = Vec::new();
    for p in &paths {
        let c = PathBuf::from(p)
            .canonicalize()
            .map_err(|_| format!("Not a readable folder: {p}"))?;
        if !c.is_dir() {
            return Err(format!("Not a folder: {p}"));
        }
        roots.push(c);
    }

    // Heavy work off the UI thread.
    tauri::async_runtime::spawn_blocking(move || {
        let mut cache = HashCache::open(&cache_path()).unwrap_or_else(|_| HashCache::memory());

        let t = Instant::now();
        let w = walk(&roots, &ScanOptions::default());
        let walk_ms = t.elapsed().as_millis();

        let t = Instant::now();
        let duplicates = find_duplicates(&w.files, &mut cache, 1);
        let hash_ms = t.elapsed().as_millis();
        let duplicate_folders = find_duplicate_folders(&w.files, &duplicates, &roots, 0.8, 3);

        let _ = cache.flush();
        ScanReport {
            files_scanned: w.files.len(),
            walk_ms,
            hash_ms,
            duplicates,
            duplicate_folders,
            roots: roots.clone(),
            similar: find_similar(&w.files),
            projects: find_projects(&w.files, &w.git_roots),
            secret_name_warnings: find_secret_names(&w.files),
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Where moved files go. One fixed folder, never user- or UI-supplied, so the UI
/// cannot redirect files elsewhere. It lives outside the scanned folders.
fn archive_root() -> PathBuf {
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
        .filter_map(|r| r.canonicalize().ok())
        .collect();
    plan_archive(&to_paths(files), &roots, &archive_root())
}

/// Re-plans from scratch (never trusts a plan sent back from the UI), then moves.
#[tauri::command]
async fn archive_execute(files: Vec<String>, roots: Vec<String>) -> Result<ExecResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let roots: Vec<PathBuf> = to_paths(roots)
            .into_iter()
            .filter_map(|r| r.canonicalize().ok())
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

#[tauri::command]
fn archive_batches() -> Vec<Journal> {
    list_batches(&archive_root())
}

#[tauri::command]
fn archive_undo(batch_id: String) -> Result<UndoResult, String> {
    undo_batch(&archive_root(), &batch_id)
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

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            scan, pick_folders, archive_preview, archive_execute, archive_batches, archive_undo,
            reveal_in_finder
        ])
        .run(tauri::generate_context!())
        .expect("error while running NEXUS");
}
