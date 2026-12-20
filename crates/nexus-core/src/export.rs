//! Save what a scan found as a file you can open in a spreadsheet or share: duplicates, large files,
//! the biggest folders, or a short text summary. Only file paths, sizes and dates are written, never
//! file contents. An export never replaces a file that is already there, and a cell can never start
//! a spreadsheet formula.

use crate::disk::FolderSize;
use crate::dupes::DupeGroup;
use crate::snapshot::LARGE_FILE_BYTES;
use crate::walk::FileEntry;
use std::path::{Path, PathBuf};

/// The most rows one export writes; the rest is reported as cut off.
pub const MAX_EXPORT_ROWS: usize = 200_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    pub text: String,
    /// More rows existed than were written.
    pub truncated: bool,
}

/// One CSV cell. Quoted when it holds a comma, quote or line break. A cell that starts with `=`, `+`,
/// `-`, `@`, a tab or a return gets a leading apostrophe so a spreadsheet shows it as text instead of running it.
pub fn csv_cell(s: &str) -> String {
    let guard = s.starts_with(['=', '+', '-', '@', '\t', '\r']) && s.parse::<f64>().is_err();
    let s: std::borrow::Cow<str> = if guard { format!("'{s}").into() } else { s.into() };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.into_owned()
    }
}

fn row(cells: &[String]) -> String {
    let mut l = cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(",");
    l.push('\n');
    l
}

pub fn export_duplicates_csv(groups: &[DupeGroup], include_noise: bool) -> Export {
    export_duplicates_csv_limited(groups, include_noise, MAX_EXPORT_ROWS)
}

/// Every copy of every set of identical files, one per row. Within a group the copies are listed in the order the scan found them.
pub fn export_duplicates_csv_limited(groups: &[DupeGroup], include_noise: bool, limit: usize) -> Export {
    let mut text = "group,size_bytes,wasted_bytes,copies,path\n".to_string();
    let (mut rows, mut truncated, mut n) = (0usize, false, 0usize);
    'outer: for g in groups.iter().filter(|g| include_noise || !g.noise) {
        n += 1;
        for p in &g.paths {
            if rows >= limit {
                truncated = true;
                break 'outer;
            }
            text.push_str(&row(&[n.to_string(), g.size.to_string(), g.wasted_bytes.to_string(), g.paths.len().to_string(), p.to_string_lossy().into_owned()]));
            rows += 1;
        }
    }
    Export { text, truncated }
}

/// Files of at least 50 MB, biggest first, at most `limit` rows.
pub fn export_large_files_csv(files: &[FileEntry], limit: usize) -> Export {
    let mut big: Vec<&FileEntry> = files.iter().filter(|f| f.size >= LARGE_FILE_BYTES).collect();
    big.sort_by(|a, b| b.size.cmp(&a.size).then(a.path.cmp(&b.path)));
    let truncated = big.len() > limit;
    let mut text = "path,size_bytes,modified_unix\n".to_string();
    for f in big.into_iter().take(limit.min(MAX_EXPORT_ROWS)) {
        text.push_str(&row(&[f.path.to_string_lossy().into_owned(), f.size.to_string(), f.mtime.to_string()]));
    }
    Export { text, truncated }
}

pub fn export_folders_csv(folders: &[FolderSize]) -> Export {
    let mut text = "path,size_bytes,files\n".to_string();
    for f in folders.iter().take(MAX_EXPORT_ROWS) {
        text.push_str(&row(&[f.path.to_string_lossy().into_owned(), f.bytes.to_string(), f.files.to_string()]));
    }
    Export { text, truncated: folders.len() > MAX_EXPORT_ROWS }
}

pub struct SummaryInput {
    pub roots: Vec<PathBuf>,
    pub files: usize,
    pub bytes: u64,
    pub wasted: u64,
    pub groups: usize,
    pub projects: usize,
    pub taken_at: i64,
}

fn size(b: u64) -> String {
    let u = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (b as f64, 0);
    while v >= 1024.0 && i < u.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", u[i])
    }
}

/// A short plain-text summary of one scan. Only numbers and the folders the user chose.
pub fn export_summary_text(s: &SummaryInput) -> String {
    let mut t = String::from("NEXUS scan summary\n==================\n");
    t.push_str(&format!("Scan time (unix seconds): {}\n", s.taken_at));
    for r in &s.roots {
        t.push_str(&format!("Folder: {}\n", r.display()));
    }
    t.push_str(&format!("Files scanned: {}\nTotal size: {}\n", s.files, size(s.bytes)));
    t.push_str(&format!("Space held by duplicate copies: {}\n", size(s.wasted)));
    t.push_str(&format!("{} {} of duplicate files\n", s.groups, if s.groups == 1 { "set" } else { "sets" }));
    t.push_str(&format!("{} {}\n", s.projects, if s.projects == 1 { "project" } else { "projects" }));
    t.push_str("\nNEXUS never deletes: duplicates are moved to the archive only when you choose, and can be undone.\n");
    t
}

/// `name.ext`, then `name (2).ext`, `name (3).ext`, … : the first one that does not exist.
pub fn unique_export_path(want: &Path) -> PathBuf {
    if !want.exists() {
        return want.to_path_buf();
    }
    let stem = want.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "nexus-report".into());
    let ext = want.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 2..10_000 {
        let p = want.with_file_name(format!("{stem} ({i}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    want.with_file_name(format!("{stem} ({}){ext}", crate::rules::now_unix()))
}

/// Write the export to a free name (never over an existing file) and return where it went.
pub fn write_export(want: &Path, text: &str) -> std::io::Result<PathBuf> {
    use std::io::Write;
    if let Some(dir) = want.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // `create_new` makes the "does it exist" check and the creation one step, so a file made in between is never replaced.
    // Excel on Windows reads a CSV as ANSI unless it starts with a byte-order mark, which garbles Arabic names.
    let bom: &[u8] = if want.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) { &[0xEF, 0xBB, 0xBF] } else { &[] };
    let mut path = unique_export_path(want);
    for _ in 0..100 {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                f.write_all(bom)?;
                f.write_all(text.as_bytes())?;
                f.sync_all()?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => path = unique_export_path(want),
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("could not find a free file name"))
}

/// The extension is decided by the program (`csv` or `txt`), never by the typed name, so a report
/// can not be saved as something that runs. A name that already ends in it is kept as it is.
pub fn force_extension(p: &Path, ext: &str) -> PathBuf {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = if name.is_empty() { "nexus-report".to_string() } else { name };
    let has = name.to_lowercase().ends_with(&format!(".{ext}"));
    p.with_file_name(if has { name } else { format!("{name}.{ext}") })
}
