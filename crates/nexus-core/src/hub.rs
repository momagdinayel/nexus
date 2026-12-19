//! Project Hub: what a "project card" needs, and how to open a project in an editor.
//!
//! Safety rules that shape this file:
//! - Branch and remote are read straight from the files in `.git`; no program is started.
//! - "Uncommitted changes" does start `git`, but only on a click, only for a repo whose own
//!   config cannot make git run other programs, with every config source that could be
//!   hostile switched off, and read-only (`--no-optional-locks`).
//! - Opening a project starts an editor or file manager from a FIXED list. The caller names
//!   one of a few `Opener`s; it never supplies a program or flags. The project path is passed
//!   as a single argument, never through a shell, and a path that looks like an option is made
//!   to start with `./` (or `--` is used) so it can never be read as one.
//! - Credentials inside a remote URL (`https://token@host/...`) are removed before the URL
//!   leaves this module.

use crate::projects::Project;
use crate::walk::FileEntry;
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Folders that hold rebuildable output or someone else's code; changes there do not mean the
/// project itself changed.
pub(crate) const IGNORED_DIRS: &[&str] =
    &["node_modules", ".git", "target", ".venv", "venv", "__pycache__", ".gradle", ".idea", "build", "dist", ".next", ".cache", "out"];

const MAX_CONFIG_BYTES: u64 = 256 * 1024;

// ---------------------------------------------------------------- git info (no process)

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GitInfo {
    pub branch: Option<String>,
    /// True when HEAD points at a commit, not a branch.
    pub detached: bool,
    /// The `origin` remote (or the first remote), with credentials removed.
    pub remote: Option<String>,
}

fn read_small(path: &Path) -> Option<String> {
    let f = fs::File::open(path).ok()?;
    let mut s = String::new();
    f.take(MAX_CONFIG_BYTES).read_to_string(&mut s).ok()?; // not valid text -> None
    Some(s)
}

/// Where the git directory really is: `.git` is a folder normally, or a small FILE
/// (`gitdir: <path>`) for worktrees and submodules.
fn git_dir(project: &Path) -> Option<PathBuf> {
    let dot = project.join(".git");
    let md = fs::symlink_metadata(&dot).ok()?;
    if md.is_dir() {
        return Some(dot);
    }
    if md.is_file() {
        let text = read_small(&dot)?;
        let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
        let p = PathBuf::from(target);
        let p = if p.is_absolute() { p } else { project.join(p) };
        return p.is_dir().then_some(p);
    }
    None
}

/// Remove `user[:password]@` from a URL. SSH-style `git@host:path` has no credential, only a
/// user name, and is returned as written.
pub fn strip_credentials(url: &str) -> String {
    if let Some(scheme_end) = url.find("://") {
        let (scheme, rest) = url.split_at(scheme_end + 3);
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_end);
        if let Some(at) = authority.rfind('@') {
            let userinfo = &authority[..at];
            // `ssh://git@host/...`: a bare user name is not a secret; keep it. A `:` means a
            // password; and for http(s) any userinfo may be a token, so drop it.
            let is_http = scheme.starts_with("http");
            if userinfo.contains(':') || is_http {
                return format!("{scheme}{}{tail}", &authority[at + 1..]);
            }
        }
    }
    url.to_string()
}

pub fn read_git_info(project: &Path) -> Option<GitInfo> {
    let gd = git_dir(project)?;
    let head = read_small(&gd.join("HEAD")).unwrap_or_default();
    let head = head.trim();
    let (branch, detached) = match head.strip_prefix("ref:") {
        Some(r) => (r.trim().strip_prefix("refs/heads/").map(|b| b.to_string()).or_else(|| Some(r.trim().to_string())), false),
        None => (None, head.len() >= 7 && head.chars().all(|c| c.is_ascii_hexdigit())),
    };
    let remote = read_small(&gd.join("config")).and_then(|c| remote_url(&c));
    Some(GitInfo { branch, detached, remote })
}

/// The `url =` of `[remote "origin"]`, or of the first remote.
fn remote_url(config: &str) -> Option<String> {
    let mut current: Option<String> = None;
    let mut first: Option<String> = None;
    let mut origin: Option<String> = None;
    for line in config.lines().take(5000) {
        let l = line.trim();
        if let Some(sec) = l.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            current = sec.strip_prefix("remote \"").and_then(|r| r.strip_suffix('"')).map(|r| r.to_string());
        } else if let (Some(name), Some(v)) = (&current, l.strip_prefix("url")) {
            let v = v.trim_start().strip_prefix('=').map(|v| v.trim());
            if let Some(v) = v {
                if name == "origin" && origin.is_none() {
                    origin = Some(v.to_string());
                }
                if first.is_none() {
                    first = Some(v.to_string());
                }
            }
        }
    }
    origin.or(first).map(|u| strip_credentials(&u))
}

// ---------------------------------------------------------------- freshness

fn in_ignored_dir(project: &Path, file: &Path) -> bool {
    file.strip_prefix(project).map(|rel| rel.components().any(|c| c.as_os_str().to_str().is_some_and(|n| IGNORED_DIRS.contains(&n)))).unwrap_or(true)
}

/// Newest modification time (Unix seconds) among the project's own files, ignoring build output
/// and dependency folders. `None` if the project has no files in the scan.
pub fn project_last_modified(project: &Project, files: &[FileEntry]) -> Option<i64> {
    files.iter().filter(|f| crate::platform::path_starts_with(&f.path, &project.path) && !in_ignored_dir(&project.path, &f.path)).map(|f| f.mtime).max()
}

// ---------------------------------------------------------------- the same project twice

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RepeatedProject {
    pub name: String,
    pub paths: Vec<PathBuf>,
}

/// Folder names too common to say "same project" about.
const GENERIC_NAMES: &[&str] = &[
    "app",
    "src",
    "lib",
    "api",
    "web",
    "backend",
    "frontend",
    "client",
    "server",
    "test",
    "tests",
    "demo",
    "example",
    "examples",
    "project",
    "code",
    "main",
    "build",
    "dist",
    "docs",
    "scripts",
    "test-project",
    "sample",
    "template",
    "new",
    "old",
    "copy",
    "backup",
    "tmp",
    "temp",
];

/// Projects whose folder has the same name (ignoring case) in more than one place. A hint to
/// look, not a claim: two folders with one name may be unrelated, so generic names are skipped.
pub fn find_repeated_projects(projects: &[Project]) -> Vec<RepeatedProject> {
    let mut by_name: std::collections::BTreeMap<String, Vec<&Project>> = std::collections::BTreeMap::new();
    for p in projects {
        let key = p.name.to_lowercase();
        if key.is_empty() || GENERIC_NAMES.contains(&key.as_str()) {
            continue;
        }
        by_name.entry(key).or_default().push(p);
    }
    by_name
        .into_values()
        .filter(|v| v.len() > 1)
        .map(|v| RepeatedProject {
            name: v[0].name.clone(),
            paths: {
                let mut p: Vec<PathBuf> = v.iter().map(|p| p.path.clone()).collect();
                p.sort();
                p
            },
        })
        .collect()
}

// ---------------------------------------------------------------- opening

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opener {
    VsCode,
    IntelliJ,
    Terminal,
    FileManager,
}

/// Only these exact names map to an opener. Anything else (case, spaces, flags) is refused.
pub fn parse_opener(name: &str) -> Option<Opener> {
    Some(match name {
        "vscode" => Opener::VsCode,
        "intellij" => Opener::IntelliJ,
        "terminal" => Opener::Terminal,
        "file_manager" => Opener::FileManager,
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// A path that cannot be mistaken for an option: made explicit with `./` when it starts with `-`.
fn safe_arg(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    if s.starts_with('-') {
        format!("./{s}")
    } else {
        s
    }
}

/// What to run to open `path` with `opener` on `os` ("macos" | "windows" | "linux").
/// Pure, so every OS's command is tested on every OS. Never a shell, never inline code.
pub fn plan_open(opener: Opener, path: &Path, os: &str) -> OpenCommand {
    let p = safe_arg(path);
    let cmd = |program: &str, args: &[&str], last: String| OpenCommand {
        program: program.to_string(),
        args: args.iter().map(|a| a.to_string()).chain(std::iter::once(last)).collect(),
    };
    match (opener, os) {
        // `open -a App path` / `open -R` are the documented macOS ways; no shell involved.
        (Opener::VsCode, "macos") => cmd("open", &["-a", "Visual Studio Code"], p),
        (Opener::IntelliJ, "macos") => cmd("open", &["-a", "IntelliJ IDEA"], p),
        (Opener::Terminal, "macos") => cmd("open", &["-a", "Terminal"], p),
        (Opener::FileManager, "macos") => cmd("open", &[], p),
        // Windows: `code` / `idea` are on PATH when installed with "add to PATH"; Explorer opens
        // a folder given one argument. `wt -d` opens Windows Terminal in a folder.
        // `code` is a .cmd batch file on Windows, and a bare name is only searched for as .exe,
        // so the extension must be explicit. Rust starts a .cmd safely (it refuses an argument it
        // cannot quote), and the failure is shown to the user instead of being ignored.
        (Opener::VsCode, "windows") => cmd("code.cmd", &["--"], p),
        (Opener::IntelliJ, "windows") => cmd("idea64.exe", &[], p),
        (Opener::Terminal, "windows") => cmd("wt.exe", &["-d"], p),
        (Opener::FileManager, "windows") => cmd("explorer.exe", &[], p),
        // Linux and anything else
        (Opener::VsCode, _) => cmd("code", &["--"], p),
        (Opener::IntelliJ, _) => cmd("idea", &[], p),
        (Opener::Terminal, _) => cmd("x-terminal-emulator", &["--working-directory"], p),
        (Opener::FileManager, _) => cmd("xdg-open", &[], p),
    }
}

/// Start the opener. The command was produced by `plan_open`; this is the only place a program
/// is spawned for "open", and it is detached (output discarded).
///
/// macOS `open` starts the app and exits at once with a non-zero code when the app is not
/// installed, so for it (and only it: `explorer.exe` exits 1 even on success, and editors keep
/// running) the exit status is checked, otherwise a click would silently do nothing.
pub fn run_open(cmd: &OpenCommand) -> Result<(), String> {
    run_open_checked(cmd, cmd.program == "open")
}

pub fn run_open_checked(cmd: &OpenCommand, check_exit: bool) -> Result<(), String> {
    let mut c = Command::new(&cmd.program);
    c.args(&cmd.args).stdin(Stdio::null()).stdout(Stdio::null());
    if check_exit {
        let out = c.stderr(Stdio::piped()).output().map_err(|e| not_found_or(e, &cmd.program))?;
        if out.status.success() {
            return Ok(());
        }
        let why = String::from_utf8_lossy(&out.stderr);
        let first = why.lines().next().unwrap_or("").trim();
        return Err(if first.contains("Unable to find application") || first.contains("-10814") {
            "That app is not installed on this Mac.".to_string()
        } else if first.is_empty() {
            "The app could not be opened.".to_string()
        } else {
            format!("The app could not be opened: {first}")
        });
    }
    c.stderr(Stdio::null()).spawn().map(|_| ()).map_err(|e| not_found_or(e, &cmd.program))
}

fn not_found_or(e: std::io::Error, program: &str) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        format!("`{program}` was not found. Is that app installed (and on your PATH on Windows)?")
    } else {
        e.to_string()
    }
}

// ---------------------------------------------------------------- uncommitted changes (runs git)

/// Config keys that make git start another program. If a repo's own config sets any of them,
/// asking for its status could run that program, so NEXUS refuses instead.
const PROGRAM_RUNNING_KEYS: &[&str] = &[
    "fsmonitor",
    "sshcommand",
    "hookspath",
    "editor",
    "pager",
    "askpass",
    "gpg.program",
    "program",
    "textconv",
    "credential.helper",
    "diff.external",
    "core.fsmonitor",
];

/// Section names that define commands to run (filters, drivers, aliases that start with `!`).
/// `include` / `includeIf` pull in another file that is not inspected here, so they are refused.
const PROGRAM_RUNNING_SECTIONS: &[&str] = &["filter", "diff", "merge", "mergetool", "difftool", "include", "includeif"];

/// Where the shared config lives. A linked worktree's own git dir has no `config`; it points to
/// the main repository's git dir with a `commondir` file.
fn common_dir(gd: &Path) -> PathBuf {
    match read_small(&gd.join("commondir")) {
        Some(t) => {
            let p = PathBuf::from(t.trim());
            if p.is_absolute() {
                p
            } else {
                gd.join(p)
            }
        }
        None => gd.to_path_buf(),
    }
}

pub fn repo_config_is_safe(project: &Path) -> bool {
    let Some(own) = git_dir(project) else { return false };
    // A per-worktree config is another file git reads and we do not inspect: refuse.
    if own.join("config.worktree").exists() {
        return false;
    }
    let gd = common_dir(&own);
    if !gd.is_dir() {
        return false;
    }
    let Some(text) = read_small(&gd.join("config")) else {
        // no config file is fine; an unreadable or oversized one is not
        return !gd.join("config").exists();
    };
    for line in text.lines() {
        let l = line.trim();
        if let Some(sec) = l.strip_prefix('[').and_then(|s| s.split(['"', ']']).next()) {
            if PROGRAM_RUNNING_SECTIONS.contains(&sec.trim().to_lowercase().as_str()) {
                return false;
            }
        }
        if let Some((k, v)) = l.split_once('=') {
            let key = k.trim().to_lowercase();
            if PROGRAM_RUNNING_KEYS.iter().any(|p| key == *p || key.ends_with(p)) {
                return false;
            }
            // an alias or value that starts with "!" runs a shell command
            if v.trim().starts_with('!') {
                return false;
            }
        }
    }
    true
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Changes {
    /// Files with changes not yet committed (modified, new, or deleted).
    pub changed: usize,
}

pub(crate) const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Run `git <args>` in `project` the guarded way: read-only, no user/system config, no prompts,
/// no file-system monitor, a hard time limit (a hung network drive must not hang the app), and
/// output size capped. Returns stdout. The caller has already checked `repo_config_is_safe`.
pub(crate) fn run_git(project: &Path, args: &[&str], timeout: std::time::Duration) -> Result<Vec<u8>, String> {
    run_program("git", project, args, timeout)
}

/// The program name is a parameter only so a test can run a stand-in that hangs.
fn run_program(program: &str, project: &Path, args: &[&str], timeout: std::time::Duration) -> Result<Vec<u8>, String> {
    // These two options are git's; a stand-in used by a test is started without them.
    let git_opts: &[&str] = if program == "git" { &["--no-optional-locks", "-c", "core.fsmonitor=false"] } else { &[] };
    let mut child = Command::new(program)
        .args(git_opts)
        .args(args)
        .current_dir(project)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "git is not installed (or not on your PATH), so changes cannot be checked.".to_string()
            } else {
                e.to_string()
            }
        })?;
    // Drain both pipes on threads so a chatty git can never block on a full pipe.
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let t_out = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = (&mut so).take(64 * 1024 * 1024).read_to_end(&mut v);
        v
    });
    let t_err = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = (&mut se).take(64 * 1024).read_to_end(&mut v);
        v
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git took too long to answer (is this folder on a slow or disconnected drive?).".into());
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let out = t_out.join().unwrap_or_default();
    let err = t_err.join().unwrap_or_default();
    if !status.success() {
        let why = String::from_utf8_lossy(&err);
        return Err(format!("git could not read this repository: {}", why.lines().next().unwrap_or("unknown error")));
    }
    Ok(out)
}

/// Exposed for the time-limit test only; not part of the public API.
#[doc(hidden)]
pub fn run_program_for_test(program: &str, project: &Path, args: &[&str], timeout: std::time::Duration) -> Result<Vec<u8>, String> {
    run_program(program, project, args, timeout)
}

fn guard(project: &Path) -> Result<(), String> {
    if git_dir(project).is_none() {
        return Err("This folder is not a git repository, so there is nothing to check.".into());
    }
    if !repo_config_is_safe(project) {
        return Err(
            "Not checked: this repository's settings make git run other programs, so NEXUS will not ask it for its status. Check it yourself in a terminal."
                .into(),
        );
    }
    Ok(())
}

/// Count uncommitted changes with `git status`. Read-only; refuses repos whose config could run
/// programs; ignores the user's and the system's global config.
pub fn check_changes(project: &Path) -> Result<Changes, String> {
    guard(project)?;
    // `--ignore-submodules=all`: a nested repository has its own config that is not inspected.
    let out = run_git(project, &["status", "--porcelain=v1", "-z", "--untracked-files=normal", "--ignore-submodules=all"], GIT_TIMEOUT)?;
    // -z: entries are NUL-separated; a rename has an extra NUL-separated "from" path.
    let mut changed = 0usize;
    let mut parts = out.split(|b| *b == 0).filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        changed += 1;
        if entry.len() >= 2 && (entry[0] == b'R' || entry[0] == b'C') {
            parts.next(); // the original name of a rename/copy: same change, not another one
        }
    }
    Ok(Changes { changed })
}

/// Commits on the current branch that its upstream does not have yet. `Ok(None)` = no upstream
/// is configured (nothing to compare with), which is different from "0 unpushed".
pub fn unpushed_commits(project: &Path) -> Result<Option<usize>, String> {
    guard(project)?;
    // Ask git whether the current branch HAS an upstream before counting: that separates the
    // normal "nothing to compare with" states (no upstream, a branch with no commits yet, a
    // detached HEAD) from a real failure, without depending on git's wording of its errors.
    match run_git(project, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"], GIT_TIMEOUT) {
        Ok(_) => {}
        Err(e) if is_no_upstream_state(&e) => return Ok(None),
        Err(e) => return Err(e),
    }
    let out = run_git(project, &["rev-list", "--count", "@{upstream}..HEAD"], GIT_TIMEOUT)?;
    Ok(String::from_utf8_lossy(&out).trim().parse().ok())
}

/// git's messages for "there is no upstream to compare with". These are normal states of a
/// repository (a new one, a detached HEAD, a local-only branch), not failures.
fn is_no_upstream_state(e: &str) -> bool {
    [
        "no upstream",
        "no such branch",
        "does not point to a branch",
        "unknown revision",
        "ambiguous argument",
        "bad revision",
        "not a valid object name",
        "Needed a single revision",
    ]
    .iter()
    .any(|m| e.contains(m))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hygiene {
    pub path: PathBuf,
    pub changed: Option<usize>,
    /// `None` when there is no upstream to compare with.
    pub unpushed: Option<usize>,
    /// Why this project could not be checked (refused config, git missing, timeout...).
    pub problem: Option<String>,
}

/// Uncommitted and unpushed work for every git project, checked in parallel with a small cap so
/// fifty repositories do not start fifty git processes at once.
pub fn hygiene_all(projects: &[&Path]) -> Vec<Hygiene> {
    use rayon::prelude::*;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build();
    let work = |p: &&Path| {
        let changed = check_changes(p);
        let unpushed = unpushed_commits(p);
        let problem = changed.as_ref().err().cloned().or_else(|| unpushed.as_ref().err().cloned());
        Hygiene { path: p.to_path_buf(), changed: changed.ok().map(|c| c.changed), unpushed: unpushed.ok().flatten(), problem }
    };
    match pool {
        Ok(pool) => pool.install(|| projects.par_iter().map(work).collect()),
        Err(_) => projects.iter().map(work).collect(),
    }
}

/// Repositories that are probably a mistake: a `.git` directly in your home folder (every file in
/// your account would show up as untracked), or directly in a folder that is usually just a
/// collection of unrelated things (Downloads, Desktop, Documents).
pub fn unusual_repos(projects: &[Project], home: &Path) -> Vec<(PathBuf, &'static str)> {
    let mut out = Vec::new();
    for p in projects.iter().filter(|p| p.has_git) {
        let same = |dir: &Path| crate::platform::comparable(&p.path) == crate::platform::comparable(dir);
        if same(home) {
            out.push((p.path.clone(), "A repository in your home folder: git would track everything in your account."));
        } else if ["Downloads", "Desktop", "Documents"].iter().any(|d| same(&home.join(d))) {
            out.push((p.path.clone(), "A repository in a folder that usually holds unrelated files."));
        }
    }
    out
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn credentials_are_stripped_only_where_there_is_one() {
        assert_eq!(strip_credentials("https://tok@github.com/a/b.git"), "https://github.com/a/b.git");
        assert_eq!(strip_credentials("http://u:p@h/x"), "http://h/x");
        assert_eq!(strip_credentials("ssh://git@h/x"), "ssh://git@h/x");
        assert_eq!(strip_credentials("git@github.com:a/b.git"), "git@github.com:a/b.git");
        assert_eq!(strip_credentials("https://github.com/a/b@c.git"), "https://github.com/a/b@c.git", "an @ in the PATH is not userinfo");
        assert_eq!(strip_credentials(""), "");
    }
}
