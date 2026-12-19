//! Safe cleanup: files are MOVED into an archive folder (never deleted), with a
//! journal that records every original path so a whole batch can be undone.
//!
//! Flow: `plan_archive` (pure preview, touches nothing) -> `execute_archive`
//! (moves, writes journal) -> `undo_batch` (moves everything back).

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedMove {
    pub from: PathBuf,
    pub to: PathBuf,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Rejected {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ArchivePlan {
    pub batch_id: String,
    pub moves: Vec<PlannedMove>,
    pub rejected: Vec<Rejected>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub batch_id: String,
    pub created_at: i64,
    pub moves: Vec<PlannedMove>,
    /// Entries restored by `undo_batch`.
    pub undone: bool,
    /// Every file this batch moved, kept for History. `moves` shrinks as `undo_batch` restores
    /// files (it means "still in the archive"), so on its own it would show an undone batch as
    /// empty. Absent in old journals; use `files()` to read whichever applies.
    #[serde(default)]
    pub moved: Vec<PlannedMove>,
    /// What created this batch (e.g. "Rules: Postman collections"). Absent in old journals.
    #[serde(default)]
    pub label: Option<String>,
}

impl Journal {
    /// The files this batch moved, for display. Falls back to `moves` for journals written
    /// before `moved` existed, and for a batch interrupted before it finished.
    pub fn files(&self) -> &[PlannedMove] {
        if self.moved.is_empty() {
            &self.moves
        } else {
            &self.moved
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ExecResult {
    pub batch_id: String,
    pub moved: usize,
    pub failed: Vec<Rejected>,
}

#[derive(Debug, Serialize)]
pub struct UndoResult {
    pub restored: usize,
    pub failed: Vec<Rejected>,
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn journal_dir(archive_root: &Path) -> PathBuf {
    archive_root.join(".nexus-journal")
}

/// A batch id that no other batch will ever have, in this program or in another running at the
/// same moment (the app and the command line share one archive). The time keeps ids sorted and
/// readable; a counter separates two made in one clock tick; the process id and the clock's
/// nanoseconds separate two programs. Two batches sharing an id would share one journal, and the
/// second journal write would erase the first batch's undo record.
pub(crate) fn new_batch_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mix = (nanos as u64) ^ (u64::from(std::process::id()) << 32) ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    format!("{}-{:08x}{:04x}", now_secs(), (mix >> 16) as u32, n & 0xffff)
}

/// Build a preview. Nothing on disk is touched.
///
/// Every file must be a regular file (symlinks refused) that lies inside one of
/// `allowed_roots` (the folders the user chose to scan) and outside `archive_root`.
pub fn plan_archive(paths: &[PathBuf], allowed_roots: &[PathBuf], archive_root: &Path) -> ArchivePlan {
    let archive_root = &crate::platform::canonical_or_self(archive_root);
    let batch_id = new_batch_id();
    let mut plan = ArchivePlan { batch_id: batch_id.clone(), moves: Vec::new(), rejected: Vec::new(), total_bytes: 0 };
    let mut seen = std::collections::HashSet::new();

    for p in paths {
        let reject = |plan: &mut ArchivePlan, why: &str| plan.rejected.push(Rejected { path: p.clone(), reason: why.to_string() });
        if !p.is_absolute() {
            reject(&mut plan, "path must be absolute");
            continue;
        }
        let Ok(md) = fs::symlink_metadata(p) else {
            reject(&mut plan, "file no longer exists");
            continue;
        };
        if md.file_type().is_symlink() {
            reject(&mut plan, "symlinks are never moved");
            continue;
        }
        if !md.is_file() {
            reject(&mut plan, "not a regular file");
            continue;
        }
        if crate::platform::is_cloud_placeholder(&md, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()) {
            reject(&mut plan, "online-only cloud file (not stored on this computer)");
            continue;
        }
        let Ok(canon) = crate::platform::canonicalize(p) else {
            reject(&mut plan, "cannot resolve path");
            continue;
        };
        if crate::platform::path_starts_with(&canon, archive_root) {
            reject(&mut plan, "already inside the archive");
            continue;
        }
        if !allowed_roots.iter().any(|r| crate::platform::path_starts_with(&canon, r)) {
            reject(&mut plan, "outside the folders you chose to scan");
            continue;
        }
        if !seen.insert(canon.clone()) {
            continue;
        }
        // Mirror the path RELATIVE to its scan root (prefixed with the root's folder
        // name) under the batch folder, so names never collide and paths stay short.
        let (root_idx, root) = allowed_roots
            .iter()
            .enumerate()
            .filter(|(_, r)| crate::platform::path_starts_with(&canon, r))
            .max_by_key(|(_, r)| r.components().count())
            .expect("checked above");
        // Two chosen folders can have the same name (`~/Work/Docs` and `~/Old/Docs`), and then
        // files with the same relative path would land on one destination and the second would
        // fail ("destination already exists"). The folder's position in the chosen list is added
        // to the name only when another chosen folder shares it.
        let name = root.file_name().unwrap_or_default().to_os_string();
        let shared = allowed_roots.iter().enumerate().any(|(i, r)| i != root_idx && r.file_name().unwrap_or_default() == name);
        let mut label = name;
        if shared {
            label.push(format!("-{}", root_idx + 1));
        }
        let mut rel = PathBuf::from(label);
        match crate::platform::path_strip_prefix(&canon, root) {
            Some(r) => rel.push(r),
            None => rel.push(&canon),
        }
        let to = archive_root.join(&batch_id).join(rel);
        plan.total_bytes += md.len();
        plan.moves.push(PlannedMove { from: canon, to, size: md.len() });
    }
    plan
}

fn hash_file(p: &Path) -> std::io::Result<blake3::Hash> {
    let mut f = fs::File::open(p)?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize())
}

/// Move `from` to `to` without ever losing data. Same-volume uses rename;
/// otherwise copy, verify the hash, and only then remove the original.
fn safe_move(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("create folder: {e}"))?;
    }
    if to.exists() {
        return Err("destination already exists".into());
    }
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_verify_remove(from, to)
}

/// The cross-drive path of a move: copy, prove the copy identical, then remove the original.
/// Separate from `safe_move` so it can be tested on one drive.
pub fn copy_verify_remove(from: &Path, to: &Path) -> Result<(), String> {
    copy_verify_remove_with(from, to, &RealIo)
}

/// The file operations a cross-drive move performs. Real code uses `RealIo`; tests swap in
/// versions that fail or corrupt on purpose, to prove the original is never lost.
#[doc(hidden)]
pub trait MoveIo {
    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64>;
    fn hash(&self, p: &Path) -> std::io::Result<blake3::Hash>;
    fn remove(&self, p: &Path) -> std::io::Result<()>;
    /// (size, modified time) of a file, or None when it cannot be read. Used to notice a file that
    /// is still being written to. The default says "unknown", which skips that extra check.
    fn stamp(&self, _p: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
        None
    }
}

struct RealIo;
impl MoveIo for RealIo {
    fn copy(&self, from: &Path, to: &Path) -> std::io::Result<u64> {
        let n = fs::copy(from, to)?;
        // Keep the original's modified time on every platform. macOS and Windows copies already do;
        // a Linux copy stamps "now", which would make a restored file look brand new and break the
        // date-based rules ("older than 30 days", "keep the oldest copy"). Failing to set it is not
        // an error: the bytes are what matter and they are verified next.
        if let Ok(t) = fs::metadata(from).and_then(|m| m.modified()) {
            if let Ok(f) = fs::File::options().write(true).open(to) {
                let _ = f.set_modified(t);
            }
        }
        Ok(n)
    }
    fn hash(&self, p: &Path) -> std::io::Result<blake3::Hash> {
        hash_file(p)
    }
    fn remove(&self, p: &Path) -> std::io::Result<()> {
        fs::remove_file(p)
    }
    fn stamp(&self, p: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
        fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()))
    }
}

#[doc(hidden)]
pub fn copy_verify_remove_with(from: &Path, to: &Path, io: &dyn MoveIo) -> Result<(), String> {
    // Different drive (or a rename the OS refused): copy, verify, then remove the original.
    // Whatever goes wrong, the half-written copy is deleted so no orphan is left behind and
    // the original is never touched until the copy is proven identical.
    let stamp_before = io.stamp(from);
    if let Err(e) = io.copy(from, to) {
        let _ = io.remove(to);
        return Err(format!("copy: {e}"));
    }
    // The COPY is hashed first and the SOURCE last, so anything written to the source while the
    // copy was being made or checked (a document still open in an editor, a download still
    // running) is seen: the two then differ, nothing is removed, and the stale copy is deleted.
    // Hashing the source first would miss every write that lands during the second hash.
    let copy_hash = io.hash(to);
    let source_hash = io.hash(from);
    let ok = match (source_hash, copy_hash) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !ok {
        let _ = io.remove(to);
        return Err("copy verification failed (the file may have changed while it was being moved); original left untouched".into());
    }
    // One last look right before removing: if the source's size or modified time moved since the
    // copy began, something is still writing to it. Keep the original and drop the copy.
    if let (Some(before), Some(after)) = (stamp_before, io.stamp(from)) {
        if before != after {
            let _ = io.remove(to);
            return Err("the file changed while it was being moved; original left untouched".into());
        }
    }
    if let Err(e) = io.remove(from) {
        // The original is still there (e.g. locked by another program). Remove the copy so
        // the file exists exactly once and nothing is reported as moved that was not.
        let _ = io.remove(to);
        return Err(format!("could not remove the original (in use by another program?): {e}"));
    }
    Ok(())
}

/// Restoring changes a batch's journal (read it, move files, write it back). Two restores at the
/// same time (a double click, a second window, the app and the command line) would each write back
/// their own copy and the last one would win, leaving the journal listing files that are already
/// restored. One restore at a time per process; the lock covers the whole read-move-write.
static RESTORE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn write_journal(archive_root: &Path, j: &Journal) -> Result<(), String> {
    let fin = journal_dir(archive_root).join(format!("{}.json", j.batch_id));
    let bytes = serde_json::to_vec_pretty(j).map_err(|e| e.to_string())?;
    crate::platform::write_atomic(&fin, &bytes).map_err(|e| e.to_string())
}

/// Execute a previously previewed plan. The journal is written BEFORE any move
/// (listing intended moves) and rewritten after, so a crash never loses track of files.
pub fn execute_archive(plan: &ArchivePlan, archive_root: &Path) -> Result<ExecResult, String> {
    execute_archive_labeled(plan, archive_root, None)
}

/// Same as `execute_archive`, recording what created the batch. The planned
/// destinations may be anywhere; `archive_root` is only where the journal lives.
pub fn execute_archive_labeled(plan: &ArchivePlan, archive_root: &Path, label: Option<String>) -> Result<ExecResult, String> {
    let mut journal = Journal { batch_id: plan.batch_id.clone(), created_at: now_secs(), moves: Vec::new(), undone: false, moved: Vec::new(), label };
    // Intent record first.
    journal.moves = plan.moves.clone();
    write_journal(archive_root, &journal)?;

    let mut done = Vec::new();
    let mut failed = Vec::new();
    for m in &plan.moves {
        // The plan was made earlier. Look again NOW: what is at this path must still be a plain
        // file. A folder or a link that took its place since the preview is never moved (a rename
        // moves a whole folder), and the journal records the size the file has right now, because
        // the one-file restore compares against it.
        let now = match fs::symlink_metadata(&m.from) {
            Ok(md) if md.is_file() => md,
            Ok(_) => {
                failed.push(Rejected {
                    path: m.from.clone(),
                    reason: "it is no longer a plain file (a folder or a link took its place), so it was not moved".into(),
                });
                continue;
            }
            Err(_) => {
                failed.push(Rejected { path: m.from.clone(), reason: "it no longer exists, so it was not moved".into() });
                continue;
            }
        };
        match safe_move(&m.from, &m.to) {
            Ok(()) => done.push(PlannedMove { size: now.len(), ..m.clone() }),
            Err(e) => failed.push(Rejected { path: m.from.clone(), reason: e }),
        }
    }
    journal.moves = done.clone();
    journal.moved = done.clone();
    write_journal(archive_root, &journal)?;
    Ok(ExecResult { batch_id: plan.batch_id.clone(), moved: done.len(), failed })
}

pub fn list_batches(archive_root: &Path) -> Vec<Journal> {
    let mut out: Vec<Journal> = fs::read_dir(journal_dir(archive_root))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
        .filter_map(|e| serde_json::from_slice(&fs::read(e.path()).ok()?).ok())
        .collect();
    out.sort_by_key(|j| std::cmp::Reverse(j.created_at));
    out
}

/// What the archive holds, from the undo journals alone (no folder walk, so it is instant and
/// cannot be slowed by a huge archive). Numbers are what NEXUS moved and has not undone; files
/// you added or removed by hand inside the archive folder are not known to it.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct ArchiveSummary {
    pub batches: usize,
    pub files_in_archive: usize,
    pub bytes_in_archive: u64,
    /// When the newest batch was made (Unix seconds).
    pub last_batch_at: Option<i64>,
    /// What made the newest batch (e.g. "Rules: PDFs"), if it recorded one.
    pub last_label: Option<String>,
}

pub fn archive_summary(archive_root: &Path) -> ArchiveSummary {
    let batches = list_batches(archive_root); // newest first; unreadable journals are skipped
    let mut s = ArchiveSummary { batches: batches.len(), ..Default::default() };
    for (i, b) in batches.iter().enumerate() {
        if i == 0 {
            s.last_batch_at = Some(b.created_at);
            s.last_label = b.label.clone();
        }
        s.files_in_archive = s.files_in_archive.saturating_add(b.moves.len());
        s.bytes_in_archive = b.moves.iter().fold(s.bytes_in_archive, |a, m| a.saturating_add(m.size));
    }
    s
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BatchInfo {
    pub batch_id: String,
    pub created_at: i64,
    pub label: Option<String>,
    /// Files this batch still holds in the archive (not yet undone).
    pub files: usize,
    pub bytes: u64,
    pub undone: bool,
}

/// One line per batch, biggest first: where the archive's space went and how old it is. Read-only.
pub fn archive_overview(archive_root: &Path) -> Vec<BatchInfo> {
    let mut v: Vec<BatchInfo> = list_batches(archive_root)
        .into_iter()
        .map(|b| BatchInfo {
            files: b.moves.len(),
            bytes: b.moves.iter().fold(0u64, |a, m| a.saturating_add(m.size)),
            batch_id: b.batch_id,
            created_at: b.created_at,
            label: b.label,
            undone: b.undone,
        })
        .collect();
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.created_at.cmp(&b.created_at)));
    v
}

/// What is at an "archived" place must be exactly what the journal says NEXUS put there: a plain
/// file (not a folder, not a link) of the recorded size. Rules move files to folders the user
/// chose, so the location itself cannot be required to be inside the archive folder; this content
/// check is what stops a damaged or edited journal from making NEXUS move something else.
/// `Ok(())` means it is safe to move back; `Err` is the reason it was left alone.
fn archived_copy_is_as_recorded(m: &PlannedMove) -> Result<(), &'static str> {
    match fs::symlink_metadata(&m.to) {
        Err(_) => Err("archived copy is missing"),
        Ok(md) if !md.is_file() => Err("what is at the archived place is not a plain file, so it was not moved"),
        Ok(md) if md.len() != m.size => Err("the archived file is not the size NEXUS recorded (it was changed), so it was not moved"),
        Ok(_) => Ok(()),
    }
}

/// Is this journal entry one NEXUS could have written? The journal is a plain file on disk, so a
/// damaged or hand-edited one must not be able to aim a restore at a file that was never archived
/// or at a place the user never had a file. Two rules, on top of `archived_copy_is_as_recorded`:
///
/// * the place to restore to must be an absolute path with no `..` in it;
/// * the archived copy must lie inside the archive folder. The one exception is a batch made by the
///   auto-organize rules (its label starts with "Rules: "), whose files go to a folder the user chose.
fn journal_move_is_plausible(archive_root: &Path, label: Option<&str>, m: &PlannedMove) -> Result<(), &'static str> {
    use std::path::Component;
    if !m.from.is_absolute() || m.from.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("the undo record names a place that is not a plain full path, so it was not moved");
    }
    if m.to.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("the undo record names an archived place that is not a plain full path, so it was not moved");
    }
    let is_rules_batch = label.is_some_and(|l| l.starts_with("Rules: "));
    if !is_rules_batch {
        let root = crate::platform::canonical_or_self(archive_root);
        let to = crate::platform::canonical_or_self(&m.to);
        if !crate::platform::path_starts_with(&to, &root) {
            return Err("the undo record names an archived copy outside the archive folder, so it was not moved");
        }
    }
    Ok(())
}

/// The most hits one search returns, whatever limit is asked for.
pub const MAX_ARCHIVED_HITS: usize = 200;

/// One archived file found by name: where it was, where it is now, and which batch holds it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ArchivedHit {
    pub batch_id: String,
    /// Where the file was before NEXUS moved it (the place a restore puts it back).
    pub original: PathBuf,
    /// Where the archived copy is now.
    pub archived: PathBuf,
    pub size: u64,
    /// When the batch was made (Unix seconds).
    pub archived_at: i64,
    /// What made the batch (for example "Rules: PDFs"), if it recorded one.
    pub label: Option<String>,
    /// The archived copy is no longer there (someone removed it outside NEXUS). Still listed, so a
    /// loss is visible instead of looking like "never archived".
    pub missing: bool,
}

/// "Where did my file go?" Search every batch's journal for files still held in the archive whose
/// name (or folder) contains every word typed. Reads journals only: archived files are never opened.
/// Newest batch first; at most `limit` (never more than `MAX_ARCHIVED_HITS`) results.
pub fn search_archived(archive_root: &Path, query: &str, limit: usize) -> Vec<ArchivedHit> {
    let words: Vec<String> = query.chars().take(200).collect::<String>().to_lowercase().split_whitespace().take(8).map(String::from).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let limit = limit.clamp(1, MAX_ARCHIVED_HITS);
    let mut out = Vec::new();
    for b in list_batches(archive_root) {
        // `moves` shrinks as files are restored: it is exactly "still in the archive".
        for m in &b.moves {
            // The whole original path, lower-cased once: it contains the file's name and its
            // folders, so one check covers "in the name or in the folder".
            let path = m.from.to_string_lossy().to_lowercase();
            if !words.iter().all(|w| path.contains(w.as_str())) {
                continue;
            }
            out.push(ArchivedHit {
                batch_id: b.batch_id.clone(),
                original: m.from.clone(),
                archived: m.to.clone(),
                size: m.size,
                archived_at: b.created_at,
                label: b.label.clone(),
                missing: fs::symlink_metadata(&m.to).is_err(),
            });
            if out.len() >= limit {
                return out;
            }
        }
    }
    out
}

/// Put ONE file of a batch back, leaving the rest in the archive.
///
/// `original` must be exactly one of the paths the batch's journal recorded as moved FROM; the
/// interface cannot name any other file. What is at the archived place must be a plain file of
/// the recorded size (a damaged or edited journal must never make NEXUS move some other thing).
/// Never overwrites: if the original place is taken, the file stays where it is and is reported.
pub fn undo_file(archive_root: &Path, batch_id: &str, original: &Path) -> Result<UndoResult, String> {
    if batch_id.is_empty() || batch_id.contains(['/', '\\']) || batch_id.contains("..") {
        return Err("invalid batch id".into());
    }
    let _lock = RESTORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = journal_dir(archive_root).join(format!("{batch_id}.json"));
    let mut j: Journal = serde_json::from_slice(&fs::read(&path).map_err(|e| format!("no such batch: {e}"))?).map_err(|e| e.to_string())?;
    let want = crate::platform::comparable(original);
    let Some(idx) = j.moves.iter().position(|m| crate::platform::comparable(&m.from) == want) else {
        return Err("That file is not in that batch (it may already be restored).".into());
    };
    let m = j.moves[idx].clone();
    let mut restored = 0;
    let mut failed = Vec::new();
    match journal_move_is_plausible(archive_root, j.label.as_deref(), &m).and_then(|()| archived_copy_is_as_recorded(&m)) {
        Err(reason) => failed.push(Rejected { path: m.from.clone(), reason: reason.into() }),
        Ok(()) => match safe_move(&m.to, &m.from) {
            Ok(()) => {
                restored = 1;
                j.moves.remove(idx);
            }
            Err(e) => failed.push(Rejected { path: m.from.clone(), reason: e }),
        },
    }
    j.undone = j.moves.is_empty();
    write_journal(archive_root, &j)?;
    Ok(UndoResult { restored, failed })
}

/// Put every file of a batch back where it came from. Never overwrites: if the
/// original location is occupied now, that file is reported and left in the archive.
pub fn undo_batch(archive_root: &Path, batch_id: &str) -> Result<UndoResult, String> {
    // The same check as `undo_file`: a backslash is a folder separator on Windows, and an empty id
    // would name the journal folder itself.
    if batch_id.is_empty() || batch_id.contains(['/', '\\']) || batch_id.contains("..") {
        return Err("invalid batch id".into());
    }
    let _lock = RESTORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = journal_dir(archive_root).join(format!("{batch_id}.json"));
    let mut j: Journal = serde_json::from_slice(&fs::read(&path).map_err(|e| format!("no such batch: {e}"))?).map_err(|e| e.to_string())?;
    let mut restored = 0;
    let mut failed = Vec::new();
    let mut remaining = Vec::new();
    let label = j.label.clone();
    for m in j.moves.drain(..) {
        if let Err(reason) = journal_move_is_plausible(archive_root, label.as_deref(), &m).and_then(|()| archived_copy_is_as_recorded(&m)) {
            failed.push(Rejected { path: m.from.clone(), reason: reason.into() });
            // Left in the journal: nothing was moved, so it is still "in the archive".
            if reason != "archived copy is missing" {
                remaining.push(m);
            }
            continue;
        }
        match safe_move(&m.to, &m.from) {
            Ok(()) => restored += 1,
            Err(e) => {
                failed.push(Rejected { path: m.from.clone(), reason: e });
                remaining.push(m);
            }
        }
    }
    j.undone = remaining.is_empty();
    j.moves = remaining;
    write_journal(archive_root, &j)?;
    Ok(UndoResult { restored, failed })
}
