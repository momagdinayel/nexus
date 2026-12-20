//! The secret check: finds likely passwords, keys and tokens INSIDE the text files of one project,
//! before they get pushed. This is the one feature that reads file contents, so it is built to be
//! as small a risk as possible:
//!
//! - It only runs with a `SecretScanConsent`, which exists only while the user has switched it on.
//! - A finding is (file, line number, kind). The matched text is NEVER stored, returned, logged or
//!   printed: it lives in memory for the length of one comparison and is dropped.
//! - It reads only files the last scan listed, inside one project, never follows links, skips
//!   binary, huge and generated files, and can be cancelled.
//! - It is a hint, not a guarantee: it will miss some secrets and flag some harmless strings.

use crate::control::{Cancelled, ScanControl};
use crate::settings::SecretScanConsent;
use crate::walk::FileEntry;
use rayon::prelude::*;
use regex::{Regex, RegexSet};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Longer lines are generated or minified. 32 KiB covers compact JSON and service-account files.
const MAX_LINE_BYTES: usize = 32 * 1024;
const MAX_PER_FILE: usize = 50;
pub const MAX_FINDINGS: usize = 500;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Finding {
    pub path: PathBuf,
    pub line: usize,
    /// What kind of secret it looks like (never its value).
    pub kind: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct LeakReport {
    pub findings: Vec<Finding>,
    pub files_checked: usize,
    pub files_skipped: usize,
    /// More findings existed than the limit; the list is cut.
    pub truncated: bool,
    /// Lines too long to check (generated or minified). Counted so "nothing found" never hides them.
    pub long_lines_skipped: usize,
}

struct Detector {
    kind: &'static str,
    re: &'static str,
    /// For detectors that need a second look at the matched text (is it a placeholder?).
    check: Option<fn(&regex::Captures) -> bool>,
}

fn ok_password_in_url(c: &regex::Captures) -> bool {
    c.get(1).is_some_and(|m| !is_placeholder(m.as_str(), ""))
}

fn ok_generic(c: &regex::Captures) -> bool {
    let key = c.get(1).map(|m| m.as_str().to_lowercase()).unwrap_or_default();
    let val = c.get(2).map(|m| m.as_str()).unwrap_or("");
    const NOT_SECRET_SUFFIX: &[&str] = &[
        "type",
        "url",
        "uri",
        "path",
        "file",
        "dir",
        "name",
        "length",
        "len",
        "count",
        "size",
        "expiry",
        "expires",
        "ttl",
        "timeout",
        "label",
        "field",
        "header",
        "prompt",
        "hint",
        "policy",
        "mode",
        "format",
        "version",
        "algorithm",
        "alg",
        "regex",
        "pattern",
        "placeholder",
        "message",
        "msg",
        "error",
        "description",
        "desc",
        "text",
        "title",
        "endpoint",
        "provider",
        "scope",
        "claim",
        "id",
        "ids",
    ];
    let key_trim = key.trim_end_matches(['"', '\'']);
    if NOT_SECRET_SUFFIX.iter().any(|s| key_trim.ends_with(&format!("_{s}")) || key_trim.ends_with(&format!(".{s}")) || key_trim.ends_with(&format!("-{s}"))) {
        return false;
    }
    !is_placeholder(val, key_trim)
}

const DETECTORS: &[Detector] = &[
    Detector { kind: "AWS access key", re: r"\b(?:AKIA|ASIA|AGPA|AIDA|AROA|ANPA)[0-9A-Z]{16}\b", check: None },
    Detector { kind: "GitHub token", re: r"\bgh[pousr]_[A-Za-z0-9]{36,255}\b", check: None },
    Detector { kind: "GitHub token", re: r"\bgithub_pat_[A-Za-z0-9_]{22,255}\b", check: None },
    Detector { kind: "private key", re: r"-----BEGIN (?:[A-Z]+ )*PRIVATE KEY(?: BLOCK)?-----", check: None },
    Detector { kind: "Slack token", re: r"\bxox[abposr]-[A-Za-z0-9-]{10,}", check: None },
    Detector { kind: "Google API key", re: r"\bAIza[0-9A-Za-z_\-]{35}\b", check: None },
    Detector { kind: "JSON web token", re: r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}", check: None },
    Detector {
        kind: "API secret key",
        re: r"\b(?:sk-ant-[A-Za-z0-9_-]{20,}|sk-(?:proj|svcacct|admin)-[A-Za-z0-9_-]{20,}|sk-[A-Za-z0-9]{32,}|[sr]k_live_[A-Za-z0-9]{16,})\b",
        check: None,
    },
    Detector { kind: "password in a web address", re: r#"[A-Za-z][A-Za-z0-9+.\-]*://[^\s/:@'"]+:([^\s/@'"]{3,})@[^\s/'"]+"#, check: Some(ok_password_in_url) },
    Detector { kind: "authorization header", re: r#"(?i)authorization["']?\s*[:=]\s*["']?(?:basic|bearer)\s+[A-Za-z0-9._~+/=\-]{12,}"#, check: None },
    Detector {
        kind: "password or token assignment",
        re: r#"(?i)([a-z0-9_.\-]*(?:password|passwd|pwd|secret|token|api[_\-]?key|apikey|access[_\-]?key|client[_\-]?secret|private[_\-]?key)[a-z0-9_.\-]*["']?)\s*[:=]\s*["']?([^\s"',;]{6,})"#,
        check: Some(ok_generic),
    },
];

struct Compiled {
    set: RegexSet,
    each: Vec<Regex>,
}

fn compiled() -> &'static Compiled {
    static C: OnceLock<Compiled> = OnceLock::new();
    C.get_or_init(|| Compiled {
        set: RegexSet::new(DETECTORS.iter().map(|d| d.re)).expect("detector patterns are valid"),
        each: DETECTORS.iter().map(|d| Regex::new(d.re).expect("detector patterns are valid")).collect(),
    })
}

fn entropy(s: &str) -> f64 {
    let mut counts = std::collections::HashMap::new();
    let mut n = 0f64;
    for c in s.chars() {
        *counts.entry(c).or_insert(0f64) += 1.0;
        n += 1.0;
    }
    if n == 0.0 {
        return 0.0;
    }
    -counts.values().map(|c| (c / n) * (c / n).log2()).sum::<f64>()
}

/// True when the whole value is a *reference* to a secret kept elsewhere, not the secret itself:
/// `$DB_PASS`, `${DB_PASS}`, `%DB_PASS%`, `{{ vault_token }}`, `<your-token>`, `[REDACTED]`,
/// `@Value("...")`, `#{var}`, a YAML tag (`!secret x`, `!Ref X`), a YAML anchor (`*name`, `&name`)
/// or a function call (`getenv("X")`, `os.environ.get('X')`).
///
/// Each shape is checked as a WHOLE, never by its first or last character: real passwords often
/// start with `! # @ * & % $` or contain brackets, and must still be reported.
fn is_reference(v: &str) -> bool {
    let b = v.as_bytes();
    let ident = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    // $NAME (upper-case, the environment-variable convention) and ${...}
    if let Some(rest) = v.strip_prefix('$') {
        if rest.starts_with('{') && rest.ends_with('}') {
            return true;
        }
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            return true;
        }
    }
    // %NAME%
    if v.len() > 2 && b[0] == b'%' && b[b.len() - 1] == b'%' && ident(&v[1..v.len() - 1]) {
        return true;
    }
    // {{ template }} and #{ruby}
    if (v.contains("{{") && v.contains("}}")) || v.starts_with("#{") {
        return true;
    }
    // <tag> and [BRACKETED WORDS]
    if v.len() > 2 && b[0] == b'<' && b[b.len() - 1] == b'>' && !v[1..v.len() - 1].contains(['<', '>']) {
        return true;
    }
    if v.len() > 2 && b[0] == b'[' && b[b.len() - 1] == b']' && v[1..v.len() - 1].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ' ')
    {
        return true;
    }
    // YAML tags `!secret`, `!Ref`: a bang and letters only
    if v.len() > 1 && b[0] == b'!' && v[1..].chars().all(|c| c.is_ascii_alphabetic()) {
        return true;
    }
    // YAML anchors / aliases `*default_password`, `&default_password`
    if v.len() > 1 && (b[0] == b'*' || b[0] == b'&') && v[1..].chars().all(|c| c.is_ascii_lowercase() || c == '_') {
        return true;
    }
    // annotation `@Value(...)` and a call `name(...)` / `a.b.c(...)`
    let call_head = v.find('(').map(|i| &v[..i]).filter(|h| !h.is_empty());
    if let Some(h) = call_head {
        let h = h.strip_prefix('@').unwrap_or(h);
        if h.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') && h.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') {
            return true;
        }
    }
    false
}

/// True for values that are obviously not a real secret: references, placeholders and repeated
/// characters.
pub(crate) fn is_placeholder(value: &str, key: &str) -> bool {
    let v = value.trim_matches(|c| c == '"' || c == '\'' || c == '`');
    let l = v.to_lowercase();
    if v.is_empty() || l == key.trim_matches(|c| c == '"' || c == '\'') {
        return true;
    }
    if is_reference(v) {
        return true;
    }
    // Code that reads a value from somewhere else: `process.env.X`, `config.db.password`,
    // `os.environ[...`, `settings.X`, `secrets.X`, `env.X`, `getenv`. A PREFIX test, so a real
    // password that merely contains one of these letters is not affected.
    const CODE_PREFIXES: &[&str] = &["process.", "os.environ", "environ", "getenv", "config.", "settings.", "secrets.", "env.", "System.getenv", "ENV["];
    if CODE_PREFIXES.iter().any(|p| l.starts_with(&p.to_lowercase())) {
        return true;
    }
    // A name or a property chain (`form.password.value`, `user_input`): code that refers to a
    // value. Real secrets are not made only of identifier words joined by dots, arrows or
    // underscores.
    let is_chain =
        (v.contains('.') || v.contains("->")) && v.split(['.', '-', '>']).all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphabetic() || c == '_'));
    if is_chain {
        return true;
    }
    // Placeholder WORDS count only when the value has no digit: `your_password_here` is a
    // placeholder, `Tr0ub4dor-your-9x` is a password that happens to contain a word.
    if !v.chars().any(|c| c.is_ascii_digit()) {
        const WORDS: &[&str] = &[
            "example",
            "sample",
            "placeholder",
            "changeme",
            "change_me",
            "change-me",
            "your",
            "dummy",
            "redacted",
            "xxxx",
            "****",
            "....",
            "todo",
            "fixme",
            "null",
            "none",
            "undefined",
            "vault",
            "replace",
            "insert",
            "enter_",
            "secret_here",
            "password_here",
        ];
        if WORDS.iter().any(|w| l.contains(w)) {
            return true;
        }
    }
    if matches!(l.as_str(), "password" | "passwd" | "secret" | "token" | "true" | "false" | "test" | "nil" | "string" | "required") {
        return true;
    }
    entropy(v) < 2.0
}

fn skip_by_name(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    const LOCKS: &[&str] = &[
        "package-lock.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "cargo.lock",
        "poetry.lock",
        "go.sum",
        "composer.lock",
        "gemfile.lock",
        "pubspec.lock",
        "packages.lock.json",
    ];
    if LOCKS.contains(&name.as_str()) || name.ends_with(".min.js") || name.ends_with(".min.css") || name.ends_with(".map") {
        return true;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    const BINARY: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "ico", "icns", "bmp", "tiff", "pdf", "zip", "gz", "tgz", "bz2", "xz", "7z", "rar", "jar", "war", "class", "so",
        "dylib", "dll", "exe", "o", "a", "lib", "bin", "dmg", "iso", "mp3", "mp4", "mov", "avi", "mkv", "wav", "woff", "woff2", "ttf", "otf", "eot", "sqlite",
        "db", "pyc", "svg", "psd",
    ];
    BINARY.contains(&ext.as_str())
}

/// Scan one file's text. Returns findings (line, kind) and whether the file was skipped.
/// (findings, skipped_whole_file, long_lines_skipped)
fn scan_file(path: &Path) -> (Vec<(usize, &'static str)>, bool, usize) {
    if skip_by_name(path) {
        return (vec![], true, 0);
    }
    // Never follow a link out of the project, and only plain files.
    match fs::symlink_metadata(path) {
        Ok(md) if md.is_file() && md.len() <= MAX_FILE_BYTES => {}
        _ => return (vec![], true, 0),
    }
    let mut buf = Vec::new();
    let Ok(f) = fs::File::open(path) else { return (vec![], true, 0) };
    if f.take(MAX_FILE_BYTES + 1).read_to_end(&mut buf).is_err() || buf.len() as u64 > MAX_FILE_BYTES {
        return (vec![], true, 0);
    }
    if buf.iter().take(8192).any(|b| *b == 0) {
        return (vec![], true, 0); // binary
    }
    let c = compiled();
    let mut out: Vec<(usize, &'static str)> = Vec::new();
    let mut long_lines = 0usize;
    for (i, raw) in buf.split(|b| *b == b'\n').enumerate() {
        if raw.len() < 8 {
            continue; // too short to hold one
        }
        if raw.len() > MAX_LINE_BYTES {
            long_lines += 1; // generated or minified: not checked, but counted so the report says so
            continue;
        }
        let line = String::from_utf8_lossy(raw);
        let line = line.trim_end_matches('\r');
        if line.contains("pragma: allowlist secret") || line.contains("nexus-ignore") {
            continue;
        }
        let hits = c.set.matches(line);
        if !hits.matched_any() {
            continue;
        }
        for idx in hits.iter() {
            let d = &DETECTORS[idx];
            // Group captures are inspected for placeholders and then dropped; never kept.
            let ok = match d.check {
                None => true,
                Some(check) => c.each[idx].captures_iter(line).any(|caps| check(&caps)),
            };
            if ok {
                if !out.iter().any(|(l, k)| *l == i + 1 && *k == d.kind) {
                    out.push((i + 1, d.kind));
                }
                break; // one finding per line is enough: the line is what you need to look at
            }
        }
        if out.len() >= MAX_PER_FILE {
            break;
        }
    }
    (out, false, long_lines)
}

/// One file's result: its findings, whether the whole file was skipped, and how many over-long
/// lines inside it were not checked.
type FileResult = (Vec<Finding>, bool, usize);

/// Check the text files of ONE project, from the files the last scan listed.
///
/// `consent` proves the user switched this on. `files` is the last scan's list; only files under
/// `project` are read.
pub fn scan_project_for_secrets(_consent: &SecretScanConsent, project: &Path, files: &[FileEntry], ctl: &ScanControl) -> Result<LeakReport, Cancelled> {
    let mine: Vec<&FileEntry> = files.iter().filter(|f| crate::platform::path_starts_with(&f.path, project)).collect();
    let results: Vec<Result<FileResult, Cancelled>> = mine
        .par_iter()
        .map(|f| {
            ctl.check()?;
            let (hits, skipped, long) = scan_file(&f.path);
            Ok((hits.into_iter().map(|(line, kind)| Finding { path: f.path.clone(), line, kind }).collect(), skipped, long))
        })
        .collect();
    let mut rep = LeakReport::default();
    for r in results {
        let (hits, skipped, long) = r?;
        rep.long_lines_skipped += long;
        if skipped {
            rep.files_skipped += 1;
        } else {
            rep.files_checked += 1;
        }
        rep.findings.extend(hits);
    }
    rep.findings.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
    if rep.findings.len() > MAX_FINDINGS {
        rep.findings.truncate(MAX_FINDINGS);
        rep.truncated = true;
    }
    Ok(rep)
}
