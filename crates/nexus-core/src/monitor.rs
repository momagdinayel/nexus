//! Background monitor: watches the folders that enabled rules point at and keeps a
//! count of "files waiting to be organized". It only REPORTS. It never moves anything;
//! moving always needs the user to preview and confirm.
//!
//! Two things make a watcher honest:
//! - Time passes without file events. A rule like "installers older than 30 days" starts
//!   matching a file purely because a day went by, so there is also a slow periodic re-check.
//! - The hash cache lives in the same folder as rules.json. Events from it are ignored, so a
//!   big scan does not wake the monitor.
//!
//! Cost model: watching is non-recursive (the rules only look at direct files), events are
//! debounced so a download that writes a file 200 times triggers one re-check, and a re-check
//! lists only the watched folders (no deep scan, no hashing).

use crate::platform::LockOk;
use crate::rules::{expand_home, list_watched_files, load_rules, now_unix};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct MonitorStatus {
    /// Files the enabled rules would move right now.
    pub pending: usize,
    pub pending_bytes: u64,
    /// Folders being watched.
    pub watching: Vec<PathBuf>,
    /// Rules file problems or rule problems, shown to the user.
    pub problems: Vec<String>,
    /// How many times the check ran (useful for tests and for "last checked").
    pub checks: u64,
}

enum Msg {
    Changed,
    Stop,
}

pub struct Monitor {
    status: Arc<Mutex<MonitorStatus>>,
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

/// One synchronous check: read the rules, list the watched folders, plan. Pure and cheap.
pub fn check_now(rules_file: &Path) -> MonitorStatus {
    let mut st = MonitorStatus::default();
    match load_rules(rules_file) {
        Err(e) => st.problems.push(e),
        Ok(set) => {
            let files = list_watched_files(&set);
            match crate::protect::try_load_protected(&crate::protect::protected_file(rules_file.parent().unwrap_or(Path::new(".")))) {
                Err(e) => st.problems.push(e),
                Ok(prot) => {
                    let plan = crate::protect::plan_rules_protected(&set, &files, now_unix(), &prot);
                    st.pending = plan.moves.len();
                    st.pending_bytes = plan.total_bytes;
                    st.problems = plan.rule_errors;
                }
            }
            st.watching = watched_dirs(&set);
        }
    }
    st
}

fn watched_dirs(set: &crate::rules::RuleSet) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        set.rules.iter().filter(|r| r.enabled).map(|r| crate::platform::canonical_or_self(&expand_home(&r.watch))).filter(|p| p.is_dir()).collect();
    v.sort();
    v.dedup();
    v
}

impl Monitor {
    /// Starts watching. `on_change` is called (from the monitor thread) with the new status
    /// whenever the pending count, folders or problems change. The first status is
    /// delivered right away.
    pub fn start<F>(rules_file: PathBuf, debounce: Duration, periodic: Duration, on_change: F) -> Monitor
    where
        F: Fn(&MonitorStatus) + Send + 'static,
    {
        let status = Arc::new(Mutex::new(MonitorStatus::default()));
        let (tx, rx) = channel::<Msg>();
        let st2 = Arc::clone(&status);
        let tx2 = tx.clone();
        let rules_parent = crate::platform::canonical_or_self(rules_file.parent().unwrap_or(Path::new(".")));
        let rules_name = rules_file.file_name().map(|n| n.to_os_string());

        let thread = std::thread::spawn(move || {
            let mut watcher: Option<RecommendedWatcher> = None;
            let mut watched: Vec<PathBuf> = Vec::new();
            let mut checks = 0u64;
            let mut last: Option<MonitorStatus> = None;

            let mut run_check = |watcher: &mut Option<RecommendedWatcher>, watched: &mut Vec<PathBuf>| {
                let mut s = check_now(&rules_file);
                checks += 1;
                s.checks = checks;

                // (Re)subscribe only when the set of folders changed (rules were edited).
                if s.watching != *watched {
                    *watcher = None;
                    let txw = tx2.clone();
                    let (rp, rn) = (rules_parent.clone(), rules_name.clone());
                    if let Ok(mut w) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                        let Ok(ev) = res else { return };
                        // Only react to rules.json itself, or to folders other than the one
                        // rules.json lives in (that folder also holds the hash cache).
                        let relevant = ev.paths.iter().any(|p| {
                            let in_rules_dir = p.parent().map(|d| crate::platform::canonical_or_self(d) == rp).unwrap_or(false);
                            !in_rules_dir || p.file_name().map(|n| n.to_os_string()) == rn
                        });
                        if relevant {
                            let _ = txw.send(Msg::Changed);
                        }
                    }) {
                        for d in &s.watching {
                            let _ = w.watch(d, RecursiveMode::NonRecursive);
                        }
                        // Editing rules.json must also trigger a re-check.
                        if let Some(parent) = rules_file.parent() {
                            if parent.is_dir() {
                                let _ = w.watch(parent, RecursiveMode::NonRecursive);
                            }
                        }
                        *watcher = Some(w);
                    }
                    *watched = s.watching.clone();
                }

                let changed = last
                    .as_ref()
                    .map(|l| (l.pending, l.pending_bytes, &l.watching, &l.problems) != (s.pending, s.pending_bytes, &s.watching, &s.problems))
                    .unwrap_or(true);
                *st2.lock_ok() = s.clone();
                if changed {
                    on_change(&s);
                }
                last = Some(s);
            };

            run_check(&mut watcher, &mut watched);
            loop {
                match rx.recv_timeout(periodic) {
                    Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    // Nothing happened for a while: re-check anyway (age-based rules).
                    Err(RecvTimeoutError::Timeout) => run_check(&mut watcher, &mut watched),
                    Ok(Msg::Changed) => {
                        // Debounce: keep draining until things have been quiet for `debounce`.
                        loop {
                            match rx.recv_timeout(debounce) {
                                Ok(Msg::Changed) => continue,
                                Ok(Msg::Stop) => return,
                                Err(RecvTimeoutError::Timeout) => break,
                                Err(RecvTimeoutError::Disconnected) => return,
                            }
                        }
                        run_check(&mut watcher, &mut watched);
                    }
                }
            }
        });

        Monitor { status, tx, thread: Some(thread) }
    }

    pub fn status(&self) -> MonitorStatus {
        self.status.lock_ok().clone()
    }

    /// Force a re-check (e.g. after the user saved rules or applied a plan).
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Changed);
    }

    pub fn stop(mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
    }
}
