//! Portable mode: if a file named `nexus-portable.txt` sits next to the program, settings, rules,
//! history and the hash cache are kept in a `nexus-data` folder beside it instead of the user's folder.
//! The archive is NOT moved by this: it stays where the app says, so files are never put on a stick by surprise.

use std::path::{Path, PathBuf};

pub const PORTABLE_MARKER: &str = "nexus-portable.txt";

/// The data folder to use for a program at `exe`, or `None` for normal mode. Creates the folder, so
/// "this place is not writable" is found now and the app falls back to normal mode.
pub fn portable_root_from(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent().filter(|d| !d.as_os_str().is_empty())?;
    if !std::fs::metadata(dir.join(PORTABLE_MARKER)).map(|m| m.is_file()).unwrap_or(false) {
        return None;
    }
    let root = dir.join("nexus-data");
    std::fs::create_dir_all(&root).ok()?;
    root.is_dir().then_some(root)
}

/// For the running program.
pub fn portable_root() -> Option<PathBuf> {
    portable_root_from(&std::env::current_exe().ok()?)
}
