use crate::prelude::*;

#[derive(Serialize)]
pub(crate) struct SearchResult {
    pub(crate) files: Vec<Hit>,
    pub(crate) projects: Vec<Project>,
}

/// Quick search over the LAST scan's list. Answers from memory; reads nothing from disk.
#[tauri::command(async)]
pub(crate) fn search(query: String, last: tauri::State<'_, LastScan>) -> Result<SearchResult, String> {
    let d = last_scan(&last)?;
    Ok(SearchResult { files: search_files(&d.files, &query, 30), projects: search_projects(&d.projects, &query, 8).into_iter().cloned().collect() })
}

#[tauri::command(async)]
pub(crate) fn recent(days: u32, last: tauri::State<'_, LastScan>) -> Result<Vec<Hit>, String> {
    let d = last_scan(&last)?;
    Ok(recent_files_in(&d.files, &d.roots, now_unix(), days.clamp(1, 365), 30))
}

/// Show a file the last scan found in the file manager (reveal; never opens or runs it).
#[tauri::command(async)]
pub(crate) fn reveal_known(path: String, last: tauri::State<'_, LastScan>) -> Result<(), String> {
    let d = last_scan(&last)?;
    let f = known_file(&d, &path).ok_or_else(|| "That file is not from the last scan.".to_string())?;
    if !f.path.exists() {
        return Err("That file no longer exists. It may have been moved or deleted.".into());
    }
    reveal_in_file_manager(&f.path).map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub(crate) struct HygieneReport {
    pub(crate) items: Vec<Hygiene>,
    pub(crate) unusual: Vec<UnusualRepo>,
}

#[derive(Serialize)]
pub(crate) struct UnusualRepo {
    pub(crate) path: PathBuf,
    pub(crate) why: &'static str,
}

/// Uncommitted and unpushed work across every git project of the last scan. Runs git (guarded),
/// and only when asked.
#[tauri::command]
pub(crate) async fn hygiene(last: tauri::State<'_, LastScan>) -> Result<HygieneReport, String> {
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
pub(crate) async fn compare(a: String, b: String, last: tauri::State<'_, LastScan>) -> Result<Comparison, String> {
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
