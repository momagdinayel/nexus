use crate::control::{Cancelled, Phase, ScanControl};
use jwalk::WalkDirGeneric;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size: u64,
    /// Modified time, seconds since the Unix epoch.
    pub mtime: i64,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Directory names that are never descended into.
    pub excludes: Vec<String>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        let excludes = [
            "node_modules",
            ".git",
            "target",
            ".venv",
            "venv",
            "__pycache__",
            ".gradle",
            ".idea",
            "Library",
            ".Trash",
            ".cache",
            // Windows: per-user app data, the recycle bin and the system restore store.
            "AppData",
            "$RECYCLE.BIN",
            "System Volume Information",
        ];
        Self {
            excludes: excludes.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Debug, Default)]
pub struct WalkResult {
    pub files: Vec<FileEntry>,
    /// Directories that contain a `.git` directory.
    pub git_roots: Vec<PathBuf>,
}

type State = ((), Option<(u64, i64)>);

/// Walk the given roots in parallel. Symlinks are never followed.
pub fn walk(roots: &[PathBuf], opts: &ScanOptions) -> WalkResult {
    walk_with(roots, opts, &Arc::new(ScanControl::new())).expect("a fresh control is never cancelled")
}

/// Like `walk`, but reports progress and stops early (with `Err(Cancelled)`)
/// when `ctl.cancel()` is called from another thread.
pub fn walk_with(
    roots: &[PathBuf],
    opts: &ScanOptions,
    ctl: &Arc<ScanControl>,
) -> Result<WalkResult, Cancelled> {
    ctl.set_phase(Phase::Walking);
    let mut out = WalkResult::default();
    let git_roots: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));
    let mut pending = 0u64;

    for root in roots {
        let excludes = opts.excludes.clone();
        let git = Arc::clone(&git_roots);
        let stop = Arc::clone(ctl);
        let walker = WalkDirGeneric::<State>::new(root)
            .follow_links(false)
            .skip_hidden(false)
            .process_read_dir(move |_depth, parent, _state, children| {
                if stop.is_cancelled() {
                    children.clear(); // do not descend any further
                    return;
                }
                for child in children.iter_mut().flatten() {
                    let ft = child.file_type();
                    let name = child.file_name().to_string_lossy();
                    if ft.is_dir() {
                        if name == ".git" {
                            git.lock().unwrap().push(parent.to_path_buf());
                        }
                        if excludes.iter().any(|e| e == name.as_ref()) {
                            child.read_children_path = None;
                        }
                    } else if ft.is_file() {
                        if let Ok(md) = child.metadata() {
                            // Online-only cloud files are never read: reading would download them.
                            if crate::platform::is_cloud_placeholder(&md, &name) {
                                continue;
                            }
                            let mtime = md
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            child.client_state = Some((md.len(), mtime));
                        }
                    }
                }
            });

        for entry in walker.into_iter().flatten() {
            if let Some((size, mtime)) = entry.client_state {
                out.files.push(FileEntry {
                    path: entry.path(),
                    size,
                    mtime,
                });
                pending += 1;
                if pending >= 256 {
                    ctl.add_found(pending);
                    pending = 0;
                    ctl.check()?;
                }
            }
        }
        ctl.add_found(pending);
        pending = 0;
        ctl.check()?;
    }

    // Do not `Arc::try_unwrap` here: jwalk's worker threads may still hold a clone of
    // the closure, which made this silently return an empty list (a race).
    out.git_roots = std::mem::take(&mut *git_roots.lock().unwrap());
    out.git_roots.sort();
    out.git_roots.dedup();
    Ok(out)
}
