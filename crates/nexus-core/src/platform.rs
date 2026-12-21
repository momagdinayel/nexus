//! The only place that knows about OS differences (macOS / Windows / Linux).
//! Everything else in NEXUS stays platform-neutral.

use std::path::{Path, PathBuf};

pub fn home_dir() -> PathBuf {
    home_from(std::env::var("HOME").ok(), std::env::var("USERPROFILE").ok(), cfg!(windows))
}

/// Pure so it can be tested for every OS. On Windows `USERPROFILE` is the real profile folder,
/// while `HOME` is often set by Git Bash / MSYS / Cygwin to a Unix-style `/c/Users/me` that is
/// not a Windows path at all, so `USERPROFILE` must win there. Elsewhere `HOME` wins. Empty
/// values count as unset.
pub fn home_from(home: Option<String>, userprofile: Option<String>, windows: bool) -> PathBuf {
    let nonempty = |v: Option<String>| v.filter(|s| !s.is_empty());
    let (home, profile) = (nonempty(home), nonempty(userprofile));
    let pick = if windows { profile.or(home) } else { home.or(profile) };
    pick.map(PathBuf::from).unwrap_or_default()
}

/// Where NEXUS keeps its own data (hash cache). Never inside scanned folders.
pub fn data_dir() -> PathBuf {
    // Portable mode: a marker file next to the program keeps everything beside it (see `portable`).
    static PORTABLE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    if let Some(p) = PORTABLE.get_or_init(crate::portable::portable_root) {
        return p.clone();
    }
    #[cfg(target_os = "macos")]
    {
        home_dir().join("Library/Application Support/nexus")
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| home_dir().join("AppData").join("Local")).join("nexus")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home_dir().join(".local/share")).join("nexus")
    }
}

pub fn default_cache_path() -> PathBuf {
    data_dir().join("cache.db")
}

/// Fixed archive location (never supplied by the UI).
pub fn default_archive_dir() -> PathBuf {
    home_dir().join("NEXUS_Archive")
}

/// `fs::canonicalize`, but on Windows it returns the normal `C:\Users\me` form instead of the
/// verbatim `\\?\C:\Users\me` form that Rust produces. Both name the same folder, but the
/// verbatim form is what users would see in the UI and what Explorer and many tools mishandle,
/// and two spellings of one path must never both be in play (`starts_with` would disagree).
/// `dunce` only strips the prefix when that is lossless (it keeps it for very long paths).
pub fn canonicalize(p: &Path) -> std::io::Result<PathBuf> {
    dunce::canonicalize(p)
}

/// Canonicalize even if the path does not exist yet: resolve the nearest existing
/// ancestor and re-append the rest. Needed so `starts_with` comparisons agree
/// (`/var` vs `/private/var` on macOS, `C:\` vs `\\?\C:\` on Windows).
pub fn canonical_or_self(p: &Path) -> PathBuf {
    if let Ok(c) = canonicalize(p) {
        return c;
    }
    let mut rest = Vec::new();
    let mut cur = p;
    while let Some(parent) = cur.parent() {
        if let Some(name) = cur.file_name() {
            rest.push(name.to_os_string());
        }
        if let Ok(c) = canonicalize(parent) {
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
        // `explorer /select,"path"` needs the path in ONE argument with backslashes, and it
        // does not understand forward slashes or the \\?\ prefix. Build the argument as raw
        // text so paths with spaces, commas or non-ASCII characters are passed through intact.
        use std::os::windows::process::CommandExt;
        let clean = dunce::simplified(path).to_string_lossy().replace('/', "\\");
        Command::new("explorer").raw_arg(format!("/select,\"{clean}\"")).spawn().map(|_| ())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let dir = path.parent().unwrap_or(path);
        Command::new("xdg-open").arg(dir).spawn().map(|_| ())
    }
}

/// True for a file whose content is NOT on this computer: a OneDrive / iCloud / Dropbox
/// "online-only" placeholder. Reading such a file makes the OS download it, so a scan that
/// hashed one would silently pull gigabytes from the cloud (and could fill the disk).
/// The scanner skips them; they are never read, hashed or moved.
///
/// - Windows: the OFFLINE / RECALL_ON_OPEN / RECALL_ON_DATA_ACCESS attribute bits.
/// - macOS: iCloud Drive keeps a hidden `.name.ext.icloud` stub instead of the file, which
///   is recognised by name (the stub is tiny and hidden, but its presence tells the user the
///   real file is not here).
#[cfg(windows)]
pub fn is_cloud_placeholder(md: &std::fs::Metadata, _name: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x40000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x400000;
    md.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0
}

#[cfg(not(windows))]
pub fn is_cloud_placeholder(_md: &std::fs::Metadata, name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".icloud")
}

/// Windows "hidden" or "system" attribute. Files like `desktop.ini` and `Thumbs.db` have it;
/// a dotfile on Unix is hidden by name instead (handled where names are checked).
#[cfg(windows)]
pub fn is_hidden_or_system(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    md.file_attributes() & (0x2 | 0x4) != 0 // HIDDEN | SYSTEM
}

#[cfg(not(windows))]
pub fn is_hidden_or_system(_md: &std::fs::Metadata) -> bool {
    false
}

/// Text-level: `\\?\C:\x` -> `C:\x` and `\\?\UNC\srv\share\x` -> `\\srv\share\x`.
/// Anything else is returned unchanged. Pure string work, so it is testable on every OS.
pub fn strip_verbatim_str(s: &str) -> std::borrow::Cow<'_, str> {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return std::borrow::Cow::Owned(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        // only drive paths (C:\...) become plain; other device paths are left alone
        let b = rest.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return std::borrow::Cow::Borrowed(rest);
        }
    }
    std::borrow::Cow::Borrowed(s)
}

/// A spelling of `p` that is safe to COMPARE with another path's: on Windows the verbatim
/// prefix is dropped even for paths over 260 characters (where `dunce` has to keep it for
/// real file access). Use for `starts_with` / `strip_prefix` only, never to open files.
pub fn comparable(p: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(strip_verbatim_str(&p.to_string_lossy()).into_owned())
    } else {
        p.to_path_buf()
    }
}

/// `p.starts_with(base)` that treats `\\?\C:\a` and `C:\a` as the same place.
pub fn path_starts_with(p: &Path, base: &Path) -> bool {
    comparable(p).starts_with(comparable(base))
}

/// `p.strip_prefix(base)` with the same spelling tolerance. `None` if `p` is not under `base`.
pub fn path_strip_prefix(p: &Path, base: &Path) -> Option<PathBuf> {
    comparable(p).strip_prefix(comparable(base)).ok().map(|r| r.to_path_buf())
}

/// Run `f`, retrying a few times when the OS says the file is momentarily in use. On Windows an
/// antivirus scan or the search indexer can hold a file open for a few milliseconds right after
/// it is written, which makes a rename fail with "access denied" / "sharing violation" even
/// though a retry a moment later succeeds. Other errors are returned at once.
pub fn retry_if_busy<T>(attempts: u32, delay: std::time::Duration, f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    retry_while(attempts, delay, is_busy_error, f)
}

/// The retry loop with the "is it worth retrying?" decision passed in, so the loop itself is
/// tested on every OS (the real predicate only ever says yes on Windows).
pub fn retry_while<T>(
    attempts: u32,
    delay: std::time::Duration,
    retryable: impl Fn(&std::io::Error) -> bool,
    mut f: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    let mut left = attempts.max(1);
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if left > 1 && retryable(&e) => {
                left -= 1;
                std::thread::sleep(delay);
            }
            Err(e) => return Err(e),
        }
    }
}

/// "In use right now" errors: Windows ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32) and
/// ERROR_LOCK_VIOLATION (33). Plain `PermissionDenied` on Unix is a real permission problem and
/// is NOT retried.
pub fn is_busy_error(e: &std::io::Error) -> bool {
    busy_code(e.raw_os_error(), cfg!(windows))
}

/// The decision, separated from the OS so every platform tests the Windows branch.
pub fn busy_code(code: Option<i32>, windows: bool) -> bool {
    windows && matches!(code, Some(5) | Some(32) | Some(33))
}

/// Replace `dest` with `tmp` in one step. `fs::rename` already replaces an existing file
/// atomically on every platform (on Windows it uses MOVEFILE_REPLACE_EXISTING), so the old
/// file is never deleted first: a crash can never leave neither file. Used for the undo
/// journal and the rules file, whose loss would be serious.
pub fn replace_file(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    retry_if_busy(6, std::time::Duration::from_millis(25), || std::fs::rename(tmp, dest))
}

/// Write `bytes` to `dest` so a reader sees either the old file or the new one, never half of
/// either, and so two writers at the same moment (two threads, the app and the command line) never
/// disturb each other. The data goes to a temporary file with a name no one else is using, then
/// replaces `dest` in one step. The old design shared ONE temporary name, so a second writer could
/// find it already renamed away ("No such file or directory") or overwrite it half-way.
pub fn write_atomic(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let unique = format!(
        "{}.{}.{}.tmp",
        dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let tmp = dest.with_file_name(unique);
    let result = std::fs::write(&tmp, bytes).and_then(|()| replace_file(&tmp, dest));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp); // never leave a stray temporary behind
    }
    result
}

/// True when a panic message only says that the other end of an output pipe went away (for
/// example `nexus scan | head`). Unix words it "Broken pipe (os error 32)"; Windows uses error
/// 109 ("The pipe has been ended") and 232 ("The pipe is being closed"), whatever the language of
/// the message. The error CODE is matched as a whole number, so `os error 1090` is not a match.
pub fn is_closed_pipe_message(text: &str) -> bool {
    if text.contains("Broken pipe") {
        return true;
    }
    let mut rest = text;
    while let Some(i) = rest.find("os error ") {
        let after = &rest[i + "os error ".len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if matches!(digits.as_str(), "32" | "109" | "232") {
            return true;
        }
        rest = after;
    }
    false
}

/// Lock a mutex even if another thread panicked while holding it. The state behind NEXUS's locks is
/// plain data that stays valid, and one panicking worker must not make every later call panic too.
pub trait LockOk<T> {
    fn lock_ok(&self) -> std::sync::MutexGuard<'_, T>;
}
impl<T> LockOk<T> for std::sync::Mutex<T> {
    fn lock_ok(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|e| e.into_inner())
    }
}
