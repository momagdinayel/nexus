//! Is everything NEXUS archived still there and unchanged?
//!
//! The first check records a short fingerprint (BLAKE3) of every archived file in `.nexus-fingerprints`
//! next to the undo journals; every later check compares against it. A file that is gone, has another
//! size or no longer matches its fingerprint is reported. NOTHING is ever changed, moved or deleted in the
//! archive: the only thing written is the fingerprint list. Honest limit: a file already damaged before
//! its first check is fingerprinted as it is; and a damaged fingerprint list is rebuilt from what is there.

use crate::archive::{list_batches, PlannedMove};
use crate::control::{Cancelled, ScanControl};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_CHECK_LISTED: usize = 1000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CheckProblem {
    pub path: PathBuf,
    pub batch_id: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq, Eq)]
pub struct ArchiveCheck {
    /// Archived files looked at.
    pub files: usize,
    /// Present and exactly as recorded.
    pub ok: usize,
    pub missing: Vec<CheckProblem>,
    pub changed: Vec<CheckProblem>,
    pub unreadable: Vec<CheckProblem>,
    /// Files seen for the first time: fingerprinted now, compared from the next check on.
    pub newly_fingerprinted: usize,
    /// Batches made by auto-organize rules (their files live in folders you chose) are not checked.
    pub rule_batches_skipped: usize,
    /// Fingerprint lists that could not be read and were started again.
    pub fingerprints_reset: usize,
    /// More problems exist than are listed.
    pub truncated: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Prints {
    /// archived path -> (size, hash)
    files: BTreeMap<String, (u64, String)>,
}

fn prints_file(archive_root: &Path, batch_id: &str) -> PathBuf {
    archive_root.join(".nexus-fingerprints").join(format!("{batch_id}.json"))
}

fn hash_of(p: &Path, ctl: &Arc<ScanControl>) -> Result<Result<String, String>, Cancelled> {
    let mut f = match std::fs::File::open(p) {
        Ok(f) => f,
        Err(e) => return Ok(Err(e.to_string())),
    };
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        ctl.check()?;
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                h.update(&buf[..n]);
                ctl.add_bytes(n as u64);
            }
            Err(e) => return Ok(Err(e.to_string())),
        }
    }
    Ok(Ok(h.finalize().to_hex().to_string()))
}

pub fn check_archive(archive_root: &Path, ctl: &Arc<ScanControl>) -> Result<ArchiveCheck, Cancelled> {
    ctl.check()?;
    let mut rep = ArchiveCheck::default();
    for j in list_batches(archive_root) {
        if j.batch_id.is_empty() || j.batch_id.contains(['/', '\\']) || j.batch_id.contains("..") {
            continue;
        }
        if j.label.as_deref().is_some_and(|l| l.starts_with("Rules: ")) {
            rep.rule_batches_skipped += 1;
            continue;
        }
        if j.moves.is_empty() {
            continue;
        }
        let pf = prints_file(archive_root, &j.batch_id);
        let mut prints: Prints = match std::fs::read(&pf) {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(p) => p,
                Err(_) => {
                    rep.fingerprints_reset += 1;
                    Prints::default()
                }
            },
            Err(_) => Prints::default(),
        };
        let mut dirty = false;
        for m in &j.moves {
            ctl.check()?;
            rep.files += 1;
            let problem = |list: fn(&mut ArchiveCheck) -> &mut Vec<CheckProblem>, rep: &mut ArchiveCheck, m: &PlannedMove, detail: String| {
                let v = list(rep);
                if v.len() < MAX_CHECK_LISTED {
                    v.push(CheckProblem { path: m.to.clone(), batch_id: j.batch_id.clone(), detail });
                } else {
                    rep.truncated = true;
                }
            };
            match std::fs::symlink_metadata(&m.to) {
                Err(_) => {
                    problem(|r| &mut r.missing, &mut rep, m, "the archived file is gone".into());
                    continue;
                }
                Ok(md) if !md.is_file() => {
                    problem(|r| &mut r.changed, &mut rep, m, "what is there is no longer a plain file".into());
                    continue;
                }
                Ok(md) if md.len() != m.size => {
                    problem(|r| &mut r.changed, &mut rep, m, format!("its size is {} bytes now, it was {} when archived", md.len(), m.size));
                    continue;
                }
                Ok(_) => {}
            }
            let h = match hash_of(&m.to, ctl)? {
                Ok(h) => h,
                Err(e) => {
                    problem(|r| &mut r.unreadable, &mut rep, m, format!("it could not be read: {e}"));
                    continue;
                }
            };
            let key = m.to.to_string_lossy().into_owned();
            match prints.files.get(&key) {
                Some((size, known)) if *size == m.size => {
                    if *known == h {
                        rep.ok += 1;
                    } else {
                        problem(|r| &mut r.changed, &mut rep, m, "its contents are not what they were when it was first checked".into());
                    }
                }
                _ => {
                    prints.files.insert(key, (m.size, h));
                    rep.newly_fingerprinted += 1;
                    rep.ok += 1;
                    dirty = true;
                }
            }
        }
        if dirty {
            // Only the fingerprint list is written; a failure to write it is not a problem with the archive.
            if let Ok(bytes) = serde_json::to_vec(&prints) {
                let _ = crate::platform::write_atomic(&pf, &bytes);
            }
        }
    }
    Ok(rep)
}
