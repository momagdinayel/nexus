use crate::prelude::*;

/// The only network request the app can make, and only when the user presses "Check for updates".
/// Which releases count (stable only, or betas too) comes from the saved setting, read now.
#[tauri::command]
pub(crate) async fn update_check() -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let channel = load_settings(&settings_path()).update_channel;
    tauri::async_runtime::spawn_blocking(move || check_for_update(&current, channel)).await.map_err(|e| e.to_string())
}

/// Install the newer version: download it, check its signature against the key built into this app,
/// run the installer and restart. Only when the user presses "Install update". `version` is the one
/// the user was shown; it is checked again against the releases page and refused if it is no longer
/// the newest of the chosen channel. Refused while a scan or another check is running, and in a
/// build without the updater (tests, other platforms).
#[tauri::command]
pub(crate) async fn update_install<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    version: String,
    scan_state: tauri::State<'_, ScanState>,
    extras: tauri::State<'_, Extras>,
) -> Result<(), String> {
    use tauri::Manager;
    if app.try_state::<UpdaterOn>().is_none() {
        return Err("Updating from inside the app is not available in this build. Use the download page.".into());
    }
    if scan_state.0.lock_ok().is_some() {
        return Err("A scan is running. Wait for it to finish, then install the update.".into());
    }
    let _busy = take_busy(&extras)?;
    let channel = load_settings(&settings_path()).update_channel;
    let current = env!("CARGO_PKG_VERSION").to_string();
    let tag = tauri::async_runtime::spawn_blocking(move || {
        let body = fetch_releases().map_err(|private| {
            if private {
                "Could not check: the releases page is private or not reachable from here.".to_string()
            } else {
                "Could not check for updates. Are you online?".to_string()
            }
        })?;
        install_target(&current, &body, channel, Some(version.as_str()))
    })
    .await
    .map_err(|e| e.to_string())??;
    let manifest = release_manifest_url(&tag).ok_or_else(|| "That version name is not one NEXUS can install.".to_string())?;
    install_update(&app, &manifest, &tag, channel).await
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
async fn install_update<R: tauri::Runtime>(app: &tauri::AppHandle<R>, manifest: &str, tag: &str, channel: UpdateChannel) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    let url: tauri::Url = manifest.parse().map_err(|_| "That version name is not one NEXUS can install.".to_string())?;
    // Only this one release's signed list is read, and the key built into this app must verify what it names.
    let updater = app.updater_builder().endpoints(vec![url]).and_then(|b| b.build()).map_err(|e| format!("Could not start the update: {e}"))?;
    let update = updater.check().await.map_err(|e| format!("Could not check for the update: {e}"))?;
    let Some(update) = update else { return Err("You already have the newest version.".into()) };
    if !manifest_matches_tag(&update.version, tag, channel) {
        return Err("The update list of that release names a different version than the one shown, so nothing was installed. Check for updates again.".into());
    }
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| format!("The update was not installed: {e}"))?;
    // Windows has already started the installer and exited; elsewhere start the new version ourselves.
    app.restart();
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
async fn install_update<R: tauri::Runtime>(_app: &tauri::AppHandle<R>, _manifest: &str, _tag: &str, _channel: UpdateChannel) -> Result<(), String> {
    Err("Updating from inside the app is not available on this system.".into())
}

/// Open the fixed releases page in the browser.
#[tauri::command]
pub(crate) fn update_open_page() -> Result<(), String> {
    run_open(&open_releases_command(std::env::consts::OS))
}

/// The disk's free space right now (cheap; Home refreshes it).
#[tauri::command]
pub(crate) fn disk_now() -> DiskStatus {
    disk_status(&home_dir())
}

/// Check the files of one project from the last scan for secrets. Refused unless the user has
/// switched the check on; the settings are read from disk on EVERY call.
#[tauri::command]
pub(crate) async fn secret_check(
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
pub(crate) async fn backup_check_run(last: tauri::State<'_, LastScan>, extras: tauri::State<'_, Extras>) -> Result<Vec<BackupItem>, String> {
    let d = last_scan(&last)?;
    let _busy = take_busy(&extras)?;
    tauri::async_runtime::spawn_blocking(move || backup_check(&d.projects, &d.files, &home_dir(), now_unix())).await.map_err(|e| e.to_string())
}

/// Look for similar pictures among the last scan's files.
#[tauri::command]
pub(crate) async fn images_find(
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

/// Which folder the user is being asked for. The window title is fixed here, so the interface
/// cannot put its own text into a system dialog.
#[tauri::command]
pub(crate) async fn pick_folder(purpose: String) -> Option<String> {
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
pub(crate) async fn verify_folders(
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

/// Rebuildable folders inside the folders of the LAST scan (the interface cannot name a folder).
#[tauri::command]
pub(crate) async fn rebuildable_find(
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
    let mut rep = res.map_err(|e| e.to_string())??;
    let prot = try_load_protected(&protected_path())?;
    rep.items.retain(|i| !prot.covers(&i.path) && !prot.covers(&i.project));
    rep.total_bytes = rep.items.iter().fold(0u64, |a, i| a.saturating_add(i.bytes));
    Ok(rep)
}

/// Empty folders, empty files and broken links inside the folders of the LAST scan.
#[tauri::command]
pub(crate) async fn tidy_find(
    last: tauri::State<'_, LastScan>,
    extras: tauri::State<'_, Extras>,
    scan_state: tauri::State<'_, ScanState>,
) -> Result<TidyReport, String> {
    let d = last_scan(&last)?;
    let _busy = take_busy(&extras)?;
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is running. Wait for it to finish.")?;
    let ctl2 = Arc::clone(&ctl);
    let res = tauri::async_runtime::spawn_blocking(move || find_tidy(&d.roots, &ctl2)).await;
    let mut rep = res.map_err(|e| e.to_string())??;
    let prot = try_load_protected(&protected_path())?;
    rep.items.retain(|i| !prot.covers(&i.path));
    rep.empty_folders = rep.items.iter().filter(|i| i.kind == TidyKind::EmptyFolder).count();
    rep.zero_byte_files = rep.items.iter().filter(|i| i.kind == TidyKind::ZeroByteFile).count();
    rep.broken_links = rep.items.iter().filter(|i| i.kind == TidyKind::BrokenLink).count();
    Ok(rep)
}

/// What is inside one folder of the last scan, biggest first, with the boxes of a treemap laid out
/// (in percent of the drawing area). Answers only from the scan's file list: no disk is read, and a
/// folder the scan did not cover is refused. With no folder given, the first scanned folder.
#[derive(Serialize)]
pub(crate) struct DiskMapView {
    #[serde(flatten)]
    pub(crate) map: DiskMap,
    /// One rectangle per entry, in the same order, as percentages of the drawing area.
    pub(crate) boxes: Vec<Rect>,
    /// The scanned folders, so the interface can offer them as the starting points.
    pub(crate) roots: Vec<PathBuf>,
}

#[tauri::command]
pub(crate) fn disk_map_get(folder: Option<String>, last: tauri::State<'_, LastScan>) -> Result<DiskMapView, String> {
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
