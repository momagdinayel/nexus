use crate::prelude::*;

/// The most folders one drop can add, so dropping a whole drive's worth of items cannot flood the list.
pub(crate) const MAX_DROPPED_FOLDERS: usize = 50;

#[derive(Debug, PartialEq)]
pub(crate) struct Dropped {
    /// Real folders, in their tidy form, each once.
    pub(crate) folders: Vec<String>,
    /// Dropped items that were not folders (files, missing or unreadable paths).
    pub(crate) ignored: usize,
}

/// What a drop onto the window may add: only folders that exist, cleaned of `..` and links in the
/// path, once each. Files are never added: NEXUS scans folders you choose.
pub(crate) fn dropped_folders(paths: &[PathBuf]) -> Dropped {
    let mut folders: Vec<String> = Vec::new();
    let mut ignored = 0;
    for p in paths {
        match nexus_core::canonicalize(p) {
            Ok(c) if c.is_dir() => {
                let s = c.to_string_lossy().into_owned();
                if folders.contains(&s) {
                    continue;
                }
                if folders.len() < MAX_DROPPED_FOLDERS {
                    folders.push(s);
                } else {
                    ignored += 1;
                }
            }
            _ => ignored += 1,
        }
    }
    Dropped { folders, ignored }
}

#[derive(Serialize, Clone)]
pub(crate) struct DropPayload {
    pub(crate) folders: Vec<String>,
    pub(crate) ignored: usize,
}

/// Is a drag already shown over the window? So the "Over" events (many per second) are not all sent on.
static DRAG_SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tell the window about a drag over it (so it can show a drop frame) and about a drop (the folders to add).
/// The checks of what was dropped can touch slow or unreachable network paths, so they run off this thread.
pub(crate) fn on_drag_drop<R: tauri::Runtime>(window: &tauri::Window<R>, event: &tauri::DragDropEvent) {
    use std::sync::atomic::Ordering::Relaxed;
    use tauri::DragDropEvent::*;
    match event {
        Enter { .. } | Over { .. } => {
            if !DRAG_SHOWN.swap(true, Relaxed) {
                let _ = window.emit("nexus:drag", true);
            }
        }
        Leave => {
            DRAG_SHOWN.store(false, Relaxed);
            let _ = window.emit("nexus:drag", false);
        }
        Drop { paths, .. } => {
            DRAG_SHOWN.store(false, Relaxed);
            let _ = window.emit("nexus:drag", false);
            let (paths, w) = (paths.clone(), window.clone());
            std::thread::spawn(move || {
                let d = dropped_folders(&paths);
                let _ = w.emit("nexus:dropped", DropPayload { folders: d.folders, ignored: d.ignored });
            });
        }
        _ => {}
    }
}
