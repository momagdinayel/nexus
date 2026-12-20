use crate::prelude::*;

#[derive(Serialize)]
pub(crate) struct ProfileView {
    pub(crate) name: String,
    pub(crate) folders: Vec<PathBuf>,
    pub(crate) schedule: Schedule,
    pub(crate) last_scanned: Option<i64>,
    /// Folders that no longer exist (unplugged drive, renamed).
    pub(crate) missing: Vec<PathBuf>,
}

pub(crate) fn profile_views(p: &Profiles) -> Vec<ProfileView> {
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
pub(crate) fn profiles_get() -> Vec<ProfileView> {
    profile_views(&load_profiles(&profiles_path()))
}

/// Save a profile from folders the user picked in the interface's folder list. Every folder is
/// re-validated here (exists, is a folder), like a scan's folders are.
#[tauri::command]
pub(crate) fn profiles_save(name: String, folders: Vec<String>, schedule: Schedule) -> Result<Vec<ProfileView>, String> {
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
pub(crate) fn profiles_delete(name: String) -> Result<Vec<ProfileView>, String> {
    let all = update_profiles(&profiles_path(), |p| {
        delete_profile(p, &name);
    })
    .map_err(|e| format!("Could not save the profiles: {e}"))?;
    Ok(profile_views(&all))
}

/// Scan a saved profile: its folders come from the saved file, never from the interface.
#[tauri::command]
pub(crate) async fn profiles_scan(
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
pub(crate) async fn pick_folders() -> Vec<String> {
    rfd::AsyncFileDialog::new()
        .set_title("Choose folders to scan (read-only)")
        .pick_folders()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.path().to_string_lossy().into_owned())
        .collect()
}
