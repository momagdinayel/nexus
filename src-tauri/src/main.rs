#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nexus_core::*;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The scan currently running (at most one). Shared with the progress/cancel commands.
#[derive(Default)]
struct ScanState(Mutex<Option<Arc<ScanControl>>>);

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
async fn scan(
    paths: Vec<String>,
    state: tauri::State<'_, ScanState>,
) -> Result<ScanReport, String> {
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
    let result = tauri::async_runtime::spawn_blocking(move || -> Result<ScanReport, String> {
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
        let _ = cache.flush();
        ctl2.set_phase(Phase::Done);
        Ok(ScanReport {
            files_scanned: w.files.len(),
            walk_ms,
            hash_ms,
            duplicates,
            duplicate_folders,
            roots: roots.clone(),
            similar: find_similar(&w.files),
            projects: find_projects(&w.files, &w.git_roots),
            secret_name_warnings: find_secret_names(&w.files),
        })
    })
    .await;

    // Always free the slot, even if the worker panicked.
    *state.0.lock().unwrap() = None;
    result.map_err(|e| e.to_string())?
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
        .manage(ScanState::default())
        .invoke_handler(tauri::generate_handler![
            scan, scan_progress, scan_cancel, pick_folders, archive_preview, archive_execute, archive_batches, archive_undo,
            reveal_in_finder
        ])
        .run(tauri::generate_context!())
        .expect("error while running NEXUS");
}
