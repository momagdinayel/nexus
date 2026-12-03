use crate::control::{Cancelled, Phase, ScanControl};
use jwalk::WalkDirGeneric;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size: u64,
    /// Modified time, seconds since the Unix epoch.
    pub mtime: i64,
    /// Which file on disk this name points to, as (device, inode) on Unix. Two names with the
    /// same identity are HARD LINKS: one file with two names, which share their storage, so
    /// archiving one of them frees nothing. `None` where the OS does not give a cheap identity
    /// (Windows file ids need an extra open per file), in which case names are treated as
    /// separate files, which can only over-state what could be freed, never lose data.
    #[serde(skip)]
    pub identity: Option<(u64, u64)>,
}

/// Threads the folder walk uses. Listing folders waits on the disk more than it computes, so a
/// handful is enough; more only adds contention on a spinning drive or a network share.
const WALK_THREADS: usize = 4;

/// (device, inode) of a file, where available without opening it.
#[cfg(unix)]
pub fn file_identity(md: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    // A file with one link cannot be a hard link of anything; skip the identity work for it.
    (md.nlink() > 1).then(|| (md.dev(), md.ino()))
}

#[cfg(not(unix))]
pub fn file_identity(_md: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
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

/// Does this `.git` FILE start with `gitdir:`? Reads at most 512 bytes, never follows a link.
fn looks_like_gitfile(p: &Path) -> bool {
    use std::io::Read;
    let Ok(md) = std::fs::symlink_metadata(p) else { return false };
    if !md.is_file() || md.len() > 4096 {
        return false;
    }
    let mut buf = [0u8; 512];
    let Ok(mut f) = std::fs::File::open(p) else { return false };
    let n = f.read(&mut buf).unwrap_or(0);
    std::str::from_utf8(&buf[..n]).map(|t| t.starts_with("gitdir:")).unwrap_or(false)
}

#[derive(Debug, Default)]
pub struct WalkResult {
    pub files: Vec<FileEntry>,
    /// Directories that contain a `.git` directory.
    pub git_roots: Vec<PathBuf>,
    /// Folders (or files) the scan could NOT read, with the reason. A scan that silently
    /// skipped a locked folder would show an incomplete duplicate list as if it were whole.
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Skipped {
    pub path: PathBuf,
    pub reason: String,
}

type State = ((), Option<(u64, i64, Option<(u64, u64)>)>);

/// Why a path cannot be listed, or `None` if it can. Pure and OS-independent so it is tested on
/// every platform; the Linux-only test builds a genuinely non-UTF-8 name on disk.
pub fn unlistable_reason(path: &std::path::Path) -> Option<&'static str> {
    path.to_str().is_none().then_some("the file name is not valid text")
}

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
    // The user may choose a folder AND one of its subfolders (or the same folder twice). A file
    // reached twice must be listed once, or it would be reported as a duplicate of itself.
    let mut seen_paths: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();

    for root in roots {
        let excludes = opts.excludes.clone();
        let git = Arc::clone(&git_roots);
        let stop = Arc::clone(ctl);
        let walker = WalkDirGeneric::<State>::new(root)
            // The walk's own threads, not rayon's shared pool. On the shared pool jwalk gives up after
            // one second if every thread is busy (another scan, the picture checker, a test run in
            // parallel) and returns NO files with one "skipped" entry: a scan that looked empty.
            // A pool of its own cannot be starved by other work, and is never waited for.
            .parallelism(jwalk::Parallelism::RayonNewPool(WALK_THREADS))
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
                        // A linked worktree or a submodule has a small FILE named .git ("gitdir: <path>")
                        // instead of a folder. Only a file that really starts that way counts.
                        if name == ".git" && looks_like_gitfile(&parent.join(".git")) {
                            git.lock().unwrap().push(parent.to_path_buf());
                        }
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
                            child.client_state = Some((md.len(), mtime, file_identity(&md)));
                        }
                    }
                }
            });

        for entry in walker {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    // jwalk reports a directory it could not list (permission denied, vanished
                    // while scanning) as an error entry. Keep it: the user must be told.
                    out.skipped.push(Skipped {
                        path: e.path().map(|p| p.to_path_buf()).unwrap_or_else(|| root.clone()),
                        reason: e.io_error().map(|i| i.to_string()).unwrap_or_else(|| e.to_string()),
                    });
                    continue;
                }
            };
            if let Some(err) = &entry.read_children_error {
                out.skipped.push(Skipped { path: entry.path(), reason: err.to_string() });
            }
            if let Some((size, mtime, identity)) = entry.client_state {
                // A name that is not valid Unicode (possible on Linux, or an unpaired surrogate on
                // Windows) cannot be sent to the interface or saved in a journal: serde refuses it,
                // which used to fail the WHOLE scan. Skip just that file and say so.
                if let Some(reason) = unlistable_reason(&entry.path()) {
                    out.skipped.push(Skipped { path: entry.path(), reason: reason.to_string() });
                    continue;
                }
                if !seen_paths.insert(entry.path()) {
                    continue; // already listed through another chosen folder that contains it
                }
                out.files.push(FileEntry {
                    path: entry.path(),
                    size,
                    mtime,
                    identity,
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
