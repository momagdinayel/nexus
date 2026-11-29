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
    let mut out = WalkResult::default();
    let git_roots: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(Vec::new()));

    for root in roots {
        let excludes = opts.excludes.clone();
        let git = Arc::clone(&git_roots);
        let walker = WalkDirGeneric::<State>::new(root)
            .follow_links(false)
            .skip_hidden(false)
            .process_read_dir(move |_depth, parent, _state, children| {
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
            }
        }
    }

    // Do not `Arc::try_unwrap` here: jwalk's worker threads may still hold a clone of
    // the closure, which made this silently return an empty list (a race).
    out.git_roots = std::mem::take(&mut *git_roots.lock().unwrap());
    out.git_roots.sort();
    out.git_roots.dedup();
    out
}
