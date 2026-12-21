use crate::prelude::*;

// ---------------------------------------------------------------- protected folders

#[derive(Serialize)]
pub(crate) struct ProtectedView {
    pub(crate) path: PathBuf,
    pub(crate) exists: bool,
}

fn protected_views(p: &Protected) -> Vec<ProtectedView> {
    p.paths.iter().map(|x| ProtectedView { path: x.clone(), exists: x.is_dir() }).collect()
}

#[tauri::command]
pub(crate) fn protected_get() -> Vec<ProtectedView> {
    protected_views(&load_protected(&protected_path()))
}

/// Protect a folder the USER chose in the folder picker (opened by this command itself).
#[tauri::command]
pub(crate) async fn protected_add_pick() -> Result<Vec<ProtectedView>, String> {
    let picked = if let Some(v) = std::env::var_os("NEXUS_PICK_FOR_TESTS").filter(|_| cfg!(test)) {
        (v != "cancel").then(|| PathBuf::from(v))
    } else {
        rfd::AsyncFileDialog::new().set_title("Leave this folder alone").pick_folder().await.map(|h| h.path().to_path_buf())
    };
    let mut p = try_load_protected(&protected_path())?;
    if let Some(dir) = picked {
        add_protected(&mut p, &dir)?;
        save_protected(&protected_path(), &p).map_err(|e| format!("Could not save the list: {e}"))?;
    }
    Ok(protected_views(&p))
}

/// Stop protecting a folder. Only a path that is on the list can be named.
#[tauri::command]
pub(crate) fn protected_remove(path: String) -> Result<Vec<ProtectedView>, String> {
    let mut p = try_load_protected(&protected_path())?;
    let want = nexus_core::platform::comparable(&PathBuf::from(&path));
    if let Some(found) = p.paths.iter().find(|x| nexus_core::platform::comparable(x) == want).cloned() {
        remove_protected(&mut p, &found);
        save_protected(&protected_path(), &p).map_err(|e| format!("Could not save the list: {e}"))?;
    }
    Ok(protected_views(&p))
}

// ---------------------------------------------------------------- old big files

/// Big files nobody has touched for a long time, from the LAST scan (nothing is read from the disk again).
#[tauri::command]
pub(crate) fn old_files_find(min_mb: Option<u64>, min_days: Option<u64>, last: tauri::State<'_, LastScan>) -> Result<OldReport, String> {
    let d = last_scan(&last)?;
    let bytes = min_mb.unwrap_or(100).min(1 << 30).saturating_mul(1024 * 1024);
    Ok(find_old_large(&d.files, now_unix(), bytes, min_days.unwrap_or(365).min(100_000)))
}

// ---------------------------------------------------------------- check the archive

#[tauri::command]
pub(crate) async fn archive_check_run(extras: tauri::State<'_, Extras>, scan_state: tauri::State<'_, ScanState>) -> Result<ArchiveCheck, String> {
    let _busy = take_busy(&extras)?;
    let (_slot, ctl) = claim_slot(&scan_state.0, "A scan is running. Wait for it to finish.")?;
    let ctl2 = Arc::clone(&ctl);
    let res = tauri::async_runtime::spawn_blocking(move || check_archive(&archive_root(), &ctl2)).await;
    res.map_err(|e| e.to_string())?.map_err(|_| "cancelled".to_string())
}

// ---------------------------------------------------------------- try one rule

/// What one rule WOULD move, without saving it, switching it on or moving anything.
#[tauri::command]
pub(crate) async fn rule_try(rule: Rule) -> Result<RulePlan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let prot = try_load_protected(&protected_path())?;
        Ok(try_rule(&rule, now_unix(), &prot))
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- settings file

#[derive(Serialize)]
pub(crate) struct SettingsFileResult {
    pub(crate) path: Option<String>,
    pub(crate) report: Option<ImportReport>,
}

async fn ask_file(save: bool) -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("NEXUS_FILE_FOR_TESTS").filter(|_| cfg!(test)) {
        return (v != "cancel").then(|| PathBuf::from(v));
    }
    let dlg = rfd::AsyncFileDialog::new().add_filter("NEXUS settings", &["json"]);
    if save {
        dlg.set_title("Save your NEXUS settings").set_file_name("nexus-settings.json").save_file().await.map(|h| h.path().to_path_buf())
    } else {
        dlg.set_title("Load NEXUS settings").pick_file().await.map(|h| h.path().to_path_buf())
    }
}

/// Read at most the size limit + 1 byte, so a special file (a pipe, a device) cannot be read without end.
fn read_capped(f: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut v = Vec::new();
    std::fs::File::open(f)?.take(MAX_BUNDLE_BYTES as u64 + 1).read_to_end(&mut v)?;
    if v.len() > MAX_BUNDLE_BYTES {
        return Err(std::io::Error::other("too big"));
    }
    Ok(v)
}

/// Save rules, pinned folders, protected folders and the update choice to a file the user names.
/// The two consent switches are never written.
#[tauri::command]
pub(crate) async fn settings_export() -> Result<SettingsFileResult, String> {
    let Some(want) = ask_file(true).await else { return Ok(SettingsFileResult { path: None, report: None }) };
    let want = force_extension(&want, "json");
    let written = tauri::async_runtime::spawn_blocking(move || {
        let rules = load_rules(&rules_path()).unwrap_or_default();
        let text = export_bundle(&rules, &load_pins(&pins_path()), &load_protected(&protected_path()), &load_settings(&settings_path()));
        write_export(&want, &text)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("Could not save the file: {e}"))?;
    Ok(SettingsFileResult { path: Some(written.to_string_lossy().into_owned()), report: None })
}

/// Add what a settings file holds to what is here. Rules arrive switched OFF; the two consent switches
/// can never be set by a file. A file that is wrong in any way changes nothing.
#[tauri::command]
pub(crate) async fn settings_import() -> Result<SettingsFileResult, String> {
    let Some(file) = ask_file(false).await else { return Ok(SettingsFileResult { path: None, report: None }) };
    let report = tauri::async_runtime::spawn_blocking(move || -> Result<ImportReport, String> {
        let md = std::fs::metadata(&file).map_err(|e| format!("Could not read that file: {e}"))?;
        if md.len() > MAX_BUNDLE_BYTES as u64 {
            return Err("That file is too big to be a NEXUS settings file.".into());
        }
        let text = String::from_utf8(read_capped(&file).map_err(|e| format!("Could not read that file: {e}"))?)
            .map_err(|_| "That is not a NEXUS settings file.".to_string())?;
        let mut rules = load_rules(&rules_path())?;
        let (mut pins, mut prot, mut settings) = (load_pins(&pins_path()), try_load_protected(&protected_path())?, load_settings(&settings_path()));
        let rep = import_bundle(&text, &mut rules, &mut pins, &mut prot, &mut settings)?;
        if rep.rules_added > 0 {
            save_rules(&rules_path(), &rules)?;
        }
        if rep.pins_added > 0 {
            save_pins(&pins_path(), &pins).map_err(|e| e.to_string())?;
        }
        if rep.protected_added > 0 {
            save_protected(&protected_path(), &prot).map_err(|e| e.to_string())?;
        }
        if rep.channel_set {
            let ch = settings.update_channel;
            update_settings(&settings_path(), |s| s.update_channel = ch).map_err(|e| e.to_string())?;
        }
        Ok(rep)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(SettingsFileResult { path: None, report: Some(report) })
}

/// Is NEXUS running from a folder it carries its data in (a USB stick, say)?
#[tauri::command]
pub(crate) fn portable_status() -> Option<String> {
    portable_root().map(|p| p.to_string_lossy().into_owned())
}
