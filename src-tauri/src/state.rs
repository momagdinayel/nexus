use crate::prelude::*;

/// The scan currently running (at most one). Shared with the progress/cancel commands.
/// Holds the "a scan or check is running" slot and frees it when dropped, on every path
/// (success, early return, panic of the worker).
pub(crate) struct SlotGuard<'a>(pub(crate) &'a Mutex<Option<Arc<ScanControl>>>);
impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock_ok() = None;
    }
}
/// Claim the slot (one scan at a time), or say why not.
pub(crate) fn claim_slot<'a>(slot: &'a Mutex<Option<Arc<ScanControl>>>, busy_msg: &str) -> Result<(SlotGuard<'a>, Arc<ScanControl>), String> {
    let ctl = Arc::new(ScanControl::new());
    let mut s = slot.lock_ok();
    if s.is_some() {
        return Err(busy_msg.to_string());
    }
    *s = Some(Arc::clone(&ctl));
    drop(s);
    Ok((SlotGuard(slot), ctl))
}

/// Present only in the real app, once the updater plugin is loaded (the test app has none).
pub(crate) struct UpdaterOn;

#[derive(Default)]
pub(crate) struct ScanState(pub(crate) Mutex<Option<Arc<ScanControl>>>);

/// Project folders found by the LAST scan. The Hub commands act only on these, so the UI cannot
/// make the app open or run git in an arbitrary folder.
#[derive(Default)]
pub(crate) struct KnownProjects(pub(crate) Mutex<Vec<PathBuf>>);

pub(crate) fn known_project(state: &KnownProjects, path: &str) -> Result<PathBuf, String> {
    let want = nexus_core::platform::comparable(&PathBuf::from(path));
    let known = state.0.lock_ok();
    known
        .iter()
        .find(|k| nexus_core::platform::comparable(k) == want)
        .cloned()
        .filter(|p| p.is_dir())
        .ok_or_else(|| "That folder is not a project from the last scan. Scan again, then retry.".to_string())
}

/// What the last scan saw. Search, recent files, compare and "show in folder" answer only from
/// this, so the interface can never name a file the scan did not find.
#[derive(Default)]
pub(crate) struct LastScan(pub(crate) Mutex<Option<Arc<ScanData>>>);

pub(crate) struct ScanData {
    pub(crate) files: Vec<FileEntry>,
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) projects: Vec<Project>,
    /// For saving reports: the duplicate sets and biggest folders of that scan, and when it finished.
    pub(crate) groups: Vec<DupeGroup>,
    pub(crate) biggest: Vec<FolderSize>,
    pub(crate) taken_at: i64,
}

pub(crate) fn last_scan(state: &LastScan) -> Result<Arc<ScanData>, String> {
    state.0.lock_ok().clone().ok_or_else(|| "Scan some folders first.".to_string())
}

/// A file that the last scan found, matched by path (either spelling on Windows).
pub(crate) fn known_file<'a>(d: &'a ScanData, path: &str) -> Option<&'a FileEntry> {
    let want = nexus_core::platform::comparable(&PathBuf::from(path));
    d.files.iter().find(|f| nexus_core::platform::comparable(&f.path) == want)
}

/// The project check and image results from the last run of each, so the interface can redraw them.
/// The secret check is deliberately NOT remembered: its answer is shown once and dropped.
#[derive(Default)]
pub(crate) struct Extras {
    /// Serialises the heavy on-demand checks so two never run at once.
    pub(crate) busy: Mutex<bool>,
}

#[derive(Debug)]
pub(crate) struct BusyGuard<'a>(pub(crate) &'a Mutex<bool>);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock_ok() = false;
    }
}
pub(crate) fn take_busy(e: &Extras) -> Result<BusyGuard<'_>, String> {
    let mut b = e.busy.lock_ok();
    if *b {
        return Err("Another check is still running. Wait for it to finish.".into());
    }
    *b = true;
    drop(b);
    Ok(BusyGuard(&e.busy))
}
