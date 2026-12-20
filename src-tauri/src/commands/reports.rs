use crate::prelude::*;

/// How scans over time compare: one row per remembered scan of the SAME folders as the last scan,
/// newest first, with what changed since the one before and what was archived in between.
#[tauri::command]
pub(crate) async fn scan_history(last: tauri::State<'_, LastScan>) -> Result<Vec<HistoryRow>, String> {
    let d = last_scan(&last)?;
    // Reading every archive journal can take a while: not on the thread that draws the window.
    tauri::async_runtime::spawn_blocking(move || {
        let records = load_history(&history_file(&data_root(), &d.roots));
        history_rows(&records, &batches_within(&list_batches(&archive_root()), &d.roots))
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub(crate) struct Exported {
    pub(crate) path: String,
    pub(crate) truncated: bool,
}

/// Where the user wants the report. Tests answer through an environment variable that only exists
/// in test builds ("cancel" means the window was closed without saving).
async fn ask_where(default_name: &str, ext: &str) -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("NEXUS_EXPORT_PATH_FOR_TESTS").filter(|_| cfg!(test)) {
        return (v != "cancel").then(|| PathBuf::from(v));
    }
    let mut dlg = rfd::AsyncFileDialog::new().set_title("Save the report").set_file_name(default_name).add_filter(ext, &[ext]);
    if let Some(dir) = dirs_home_documents() {
        dlg = dlg.set_directory(dir);
    }
    dlg.save_file().await.map(|h| h.path().to_path_buf())
}

fn dirs_home_documents() -> Option<PathBuf> {
    let h = home_dir();
    let docs = h.join("Documents");
    docs.is_dir().then_some(docs).or(Some(h))
}

/// Save part of the last scan as a spreadsheet file (CSV) or a short text summary. The page names only
/// WHICH report; the place is chosen by the user in the system's save window, the extension is added
/// here, and an existing file is never replaced. Paths, sizes and dates only: never file contents.
#[tauri::command]
pub(crate) async fn export_report(kind: String, last: tauri::State<'_, LastScan>) -> Result<Option<Exported>, String> {
    let (stem, ext) = match kind.as_str() {
        "duplicates" => ("nexus-duplicates", "csv"),
        "large" => ("nexus-large-files", "csv"),
        "folders" => ("nexus-biggest-folders", "csv"),
        "summary" => ("nexus-summary", "txt"),
        _ => return Err("Unknown report.".into()),
    };
    let d = last_scan(&last)?;
    let export = match kind.as_str() {
        "duplicates" => export_duplicates_csv(&d.groups, false),
        "large" => export_large_files_csv(&d.files, MAX_EXPORT_ROWS),
        "folders" => export_folders_csv(&d.biggest),
        _ => Export {
            text: export_summary_text(&SummaryInput {
                roots: d.roots.clone(),
                files: d.files.len(),
                bytes: d.files.iter().fold(0u64, |a, f| a.saturating_add(f.size)),
                wasted: d.groups.iter().filter(|g| !g.noise).fold(0u64, |a, g| a.saturating_add(g.wasted_bytes)),
                groups: d.groups.iter().filter(|g| !g.noise).count(),
                projects: d.projects.len(),
                taken_at: d.taken_at,
            }),
            truncated: false,
        },
    };
    let Some(want) = ask_where(&format!("{stem}.{ext}"), ext).await else { return Ok(None) };
    let want = force_extension(&want, ext);
    let written = tauri::async_runtime::spawn_blocking(move || write_export(&want, &export.text).map(|p| (p, export.truncated)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Could not save the report: {e}"))?;
    Ok(Some(Exported { path: written.0.to_string_lossy().into_owned(), truncated: written.1 }))
}
