//! The only place that knows about OS differences (macOS / Windows / Linux).
//! Everything else in NEXUS stays platform-neutral.

use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// Where NEXUS keeps its own data (hash cache). Never inside scanned folders.
pub fn data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home_dir().join("Library/Application Support/nexus")
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
            .join("nexus")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".local/share"))
            .join("nexus")
    }
}

pub fn default_cache_path() -> PathBuf {
    data_dir().join("cache.db")
}

/// Fixed archive location (never supplied by the UI).
pub fn default_archive_dir() -> PathBuf {
    home_dir().join("NEXUS_Archive")
}

/// Canonicalize even if the path does not exist yet: resolve the nearest existing
/// ancestor and re-append the rest. Needed so `starts_with` comparisons agree
/// (`/var` vs `/private/var` on macOS, `C:\` vs `\\?\C:\` on Windows).
pub fn canonical_or_self(p: &Path) -> PathBuf {
    if let Ok(c) = p.canonicalize() {
        return c;
    }
    let mut rest = Vec::new();
    let mut cur = p;
    while let Some(parent) = cur.parent() {
        if let Some(name) = cur.file_name() {
            rest.push(name.to_os_string());
        }
        if let Ok(c) = parent.canonicalize() {
            let mut out = c;
            for n in rest.iter().rev() {
                out.push(n);
            }
            return out;
        }
        cur = parent;
    }
    p.to_path_buf()
}

/// Show a file in the OS file manager (reveal only; never opens or runs it).
pub fn reveal_in_file_manager(path: &Path) -> std::io::Result<()> {
    use std::process::Command;
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-R").arg(path).spawn().map(|_| ())
    }
    #[cfg(target_os = "windows")]
    {
        // explorer wants a single `/select,<path>` argument.
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path.as_os_str());
        Command::new("explorer").arg(arg).spawn().map(|_| ())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let dir = path.parent().unwrap_or(path);
        Command::new("xdg-open").arg(dir).spawn().map(|_| ())
    }
}
