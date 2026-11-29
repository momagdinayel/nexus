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
    similar: Vec<SimilarGroup>,
    projects: Vec<Project>,
    secret_name_warnings: Vec<SecretWarning>,
}

fn cache_path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/nexus/cache.db")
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

        let _ = cache.flush();
        ScanReport {
            files_scanned: w.files.len(),
            walk_ms,
            hash_ms,
            duplicates,
            similar: find_similar(&w.files),
            projects: find_projects(&w.files, &w.git_roots),
            secret_name_warnings: find_secret_names(&w.files),
        }
    })
    .await
    .map_err(|e| e.to_string())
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
        .invoke_handler(tauri::generate_handler![scan, pick_folders])
        .run(tauri::generate_context!())
        .expect("error while running NEXUS");
}
