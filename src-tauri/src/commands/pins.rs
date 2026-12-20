use crate::prelude::*;

#[derive(Serialize)]
pub(crate) struct PinView {
    pub(crate) path: PathBuf,
    pub(crate) exists: bool,
}

pub(crate) fn pin_views(p: &Pins) -> Vec<PinView> {
    p.paths.iter().map(|x| PinView { path: x.clone(), exists: x.is_dir() }).collect()
}

#[tauri::command]
pub(crate) fn pins_get() -> Vec<PinView> {
    pin_views(&load_pins(&pins_path()))
}

/// Pin a folder the USER chose in the folder picker (the UI cannot pass an arbitrary path here:
/// the picker is opened by this command itself).
#[tauri::command]
pub(crate) async fn pins_add_pick() -> Result<Vec<PinView>, String> {
    let picked = rfd::AsyncFileDialog::new().set_title("Pin a folder").pick_folder().await;
    let mut p = load_pins(&pins_path());
    if let Some(h) = picked {
        add_pin(&mut p, h.path())?;
        save_pins(&pins_path(), &p).map_err(|e| format!("Could not save your pins: {e}"))?;
    }
    Ok(pin_views(&p))
}

/// Pin a project folder the last scan found (one click from the project card).
#[tauri::command]
pub(crate) fn pins_add_project(path: String, known: tauri::State<'_, KnownProjects>) -> Result<Vec<PinView>, String> {
    let project = known_project(&known, &path)?;
    let mut p = load_pins(&pins_path());
    add_pin(&mut p, &project)?;
    save_pins(&pins_path(), &p).map_err(|e| format!("Could not save your pins: {e}"))?;
    Ok(pin_views(&p))
}

/// Remove a pin. Only paths that are currently pinned can be named; it removes nothing else.
#[tauri::command]
pub(crate) fn pins_remove(path: String) -> Result<Vec<PinView>, String> {
    let mut p = load_pins(&pins_path());
    let want = nexus_core::platform::comparable(&PathBuf::from(&path));
    if let Some(found) = p.paths.iter().find(|x| nexus_core::platform::comparable(x) == want).cloned() {
        remove_pin(&mut p, &found);
        save_pins(&pins_path(), &p).map_err(|e| format!("Could not save your pins: {e}"))?;
    }
    Ok(pin_views(&p))
}

/// Open a pinned folder in the file manager. Only a path that IS pinned is accepted.
#[tauri::command(async)]
pub(crate) fn pins_open(path: String) -> Result<(), String> {
    let p = load_pins(&pins_path());
    let want = nexus_core::platform::comparable(&PathBuf::from(&path));
    let found = p.paths.iter().find(|x| nexus_core::platform::comparable(x) == want).ok_or_else(|| "That folder is not pinned.".to_string())?;
    if !found.is_dir() {
        return Err("That folder no longer exists. It may have been moved, renamed or unplugged.".into());
    }
    run_open(&plan_open(Opener::FileManager, found, std::env::consts::OS))
}
