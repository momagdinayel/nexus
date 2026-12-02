//! Compare two files that look like versions of each other: size, dates, and for text files a
//! line-by-line difference. It never says which one is "newer" or "right": that stays your call.

use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::Path;

/// Text comparison limits: a huge file must not hang or exhaust memory.
const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_DIFF_LINES: usize = 400;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SideInfo {
    pub size: u64,
    pub mtime: Option<i64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DiffLine {
    /// "same" | "removed" (only in the first file) | "added" (only in the second)
    pub kind: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Comparison {
    pub a: SideInfo,
    pub b: SideInfo,
    pub identical: bool,
    /// None when a text diff is not possible; `reason` then says why.
    pub diff: Option<Vec<DiffLine>>,
    pub truncated: bool,
    pub reason: Option<String>,
}

fn info(p: &Path) -> Result<SideInfo, String> {
    let md = fs::metadata(p).map_err(|_| "A file could not be read. It may have been moved or deleted.".to_string())?;
    if !md.is_file() {
        return Err("Only files can be compared.".into());
    }
    let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
    Ok(SideInfo { size: md.len(), mtime })
}

fn read_text(p: &Path) -> Result<Option<String>, String> {
    let f = fs::File::open(p).map_err(|_| "A file could not be opened.".to_string())?;
    let mut buf = Vec::new();
    f.take(MAX_TEXT_BYTES + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    if buf.len() as u64 > MAX_TEXT_BYTES || buf.contains(&0) {
        return Ok(None); // too big, or binary
    }
    Ok(String::from_utf8(buf).ok())
}

/// Compare two files. The caller (the app) only passes files from the last scan, and a file the
/// secret-name check flags is refused in the app layer, so a key or token is never put on screen.
pub fn compare_files(a: &Path, b: &Path) -> Result<Comparison, String> {
    let (ia, ib) = (info(a)?, info(b)?);
    // Same size and same content bytes? Hash both (streamed) so large files are fine.
    let identical = ia.size == ib.size && file_hash(a)? == file_hash(b)?;
    if identical {
        return Ok(Comparison { a: ia, b: ib, identical: true, diff: None, truncated: false, reason: Some("The two files are identical.".into()) });
    }
    let (ta, tb) = (read_text(a)?, read_text(b)?);
    let (Some(ta), Some(tb)) = (ta, tb) else {
        return Ok(Comparison {
            a: ia,
            b: ib,
            identical: false,
            diff: None,
            truncated: false,
            reason: Some("The files differ. They are binary, not plain text, or too large to show line by line.".into()),
        });
    };
    let d = similar::TextDiff::from_lines(&ta, &tb);
    let mut lines = Vec::new();
    let mut truncated = false;
    for c in d.iter_all_changes() {
        let kind = match c.tag() {
            similar::ChangeTag::Equal => "same",
            similar::ChangeTag::Delete => "removed",
            similar::ChangeTag::Insert => "added",
        };
        if lines.len() >= MAX_DIFF_LINES {
            truncated = true;
            break;
        }
        lines.push(DiffLine { kind, text: c.value().trim_end_matches(['\n', '\r']).chars().take(500).collect() });
    }
    Ok(Comparison { a: ia, b: ib, identical: false, diff: Some(compact_context(lines, 2)), truncated, reason: None })
}

/// Keep changed lines plus `ctx` unchanged lines around them; replace the rest with one marker.
fn compact_context(lines: Vec<DiffLine>, ctx: usize) -> Vec<DiffLine> {
    let n = lines.len();
    let mut keep = vec![false; n];
    for (i, l) in lines.iter().enumerate() {
        if l.kind != "same" {
            let (from, to) = (i.saturating_sub(ctx), (i + ctx).min(n.saturating_sub(1)));
            keep[from..=to].iter_mut().for_each(|k| *k = true);
        }
    }
    let mut out = Vec::new();
    let mut skipping = false;
    for (l, k) in lines.into_iter().zip(keep) {
        if k {
            skipping = false;
            out.push(l);
        } else if !skipping {
            skipping = true;
            out.push(DiffLine { kind: "gap", text: "…".into() });
        }
    }
    out
}

fn file_hash(p: &Path) -> Result<[u8; 32], String> {
    let mut f = fs::File::open(p).map_err(|_| "A file could not be opened.".to_string())?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(*h.finalize().as_bytes())
}
