use crate::prelude::*;

/// The newest result of a SCHEDULED scan, waiting to be shown. It is handed to the interface only
/// when the interface has nothing loaded (a freshly opened window), so a scheduled scan can never
/// change the results under someone who is in the middle of ticking files.
#[derive(Default)]
pub(crate) struct Scheduled(pub(crate) Mutex<Option<ScheduledResult>>);

pub(crate) struct ScheduledResult {
    pub(crate) profile: String,
    pub(crate) at: i64,
    pub(crate) report: ScanReport,
    pub(crate) data: Arc<ScanData>,
}

#[derive(Serialize)]
pub(crate) struct ScheduledView {
    pub(crate) profile: String,
    pub(crate) at: i64,
    pub(crate) report: ScanReport,
}

/// Take the waiting scheduled result (once), making it the "last scan" for search and the
/// project checks. Returns None when there is nothing waiting.
#[tauri::command]
pub(crate) fn scheduled_result_take(
    sched: tauri::State<'_, Scheduled>,
    known: tauri::State<'_, KnownProjects>,
    last: tauri::State<'_, LastScan>,
) -> Option<ScheduledView> {
    let r = sched.0.lock_ok().take()?;
    *known.0.lock_ok() = r.report.projects.iter().map(|p| p.project.path.clone()).collect();
    *last.0.lock_ok() = Some(r.data);
    Some(ScheduledView { profile: r.profile, at: r.at, report: r.report })
}

/// What the weekly summary says, from a scan's results. `pending` is the files waiting for rules.
pub(crate) fn summary_facts_from(report: &ScanReport, data: &ScanData, pending: usize, now: i64) -> SummaryFacts {
    let at_risk = backup_check(&data.projects, &data.files, &home_dir(), now).iter().filter(|i| i.risk == Risk::AtRisk).count();
    SummaryFacts {
        projects_at_risk: at_risk,
        reclaimable_bytes: report.duplicates.groups.iter().filter(|g| !g.noise).fold(0u64, |a, g| a.saturating_add(g.wasted_bytes)),
        new_large_files: report.changes.new_large.len(),
        rules_waiting: pending,
        disk_low: matches!(report.disk.level, DiskLevel::Low | DiskLevel::Critical),
    }
}

/// What one pass of the background scheduler did (so tests can check it).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Tick {
    Idle,
    /// A scan was running or the app was busy; nothing was marked, try again next pass.
    Busy,
    Scanned(String),
    SummarySent,
    /// The summary was due but there was nothing worth a notification.
    SummaryQuiet,
}

/// One pass: first a due scheduled scan (at most one), otherwise the weekly summary. `notify`
/// shows a system notification. Runs on a background thread; blocks while a scan runs.
pub(crate) fn scheduler_tick<R: tauri::Runtime>(app: &tauri::AppHandle<R>, now: i64, notify: &dyn Fn(&str, &str)) -> Tick {
    // 1. a scheduled scan that is due
    let profiles = load_profiles(&profiles_path());
    if let Some(p) = next_due(&profiles, now) {
        let name = p.name.clone();
        let present: Vec<String> = p.folders.iter().filter(|f| f.is_dir()).map(|f| f.to_string_lossy().into_owned()).collect();
        // Mark it before and whatever happens, so an unplugged drive is retried at the next
        // interval, not every minute.
        let busy = app.state::<ScanState>().0.lock_ok().is_some();
        if busy {
            return Tick::Busy;
        }
        let _ = update_profiles(&profiles_path(), |p| mark_scanned(p, &name, now));
        let Ok(roots) = canonical_roots(&present) else { return Tick::Scanned(name) };
        let st = app.state::<ScanState>();
        let Ok((slot, ctl)) = claim_slot(&st.0, "busy") else { return Tick::Busy };
        let res = run_scan(roots, &ctl);
        drop(slot);
        if let Ok((report, data)) = res {
            *app.state::<Scheduled>().0.lock_ok() = Some(ScheduledResult { profile: name.clone(), at: now, report, data: Arc::new(data) });
            // Tell an open window there is a result waiting (it takes it only if it has nothing loaded).
            let _ = app.emit("nexus:scheduled", name.clone());
        }
        return Tick::Scanned(name);
    }

    // 2. the weekly summary
    let settings = load_settings(&settings_path());
    if !summary_due(settings.weekly_summary_enabled, settings.last_summary_week, now) {
        return Tick::Idle;
    }
    let pending = app.state::<MonitorState>().monitor.lock_ok().as_ref().map(|m| m.status().pending).unwrap_or(0);
    let facts = {
        let sched = app.state::<Scheduled>();
        let held = sched.0.lock_ok();
        let last = app.state::<LastScan>();
        let last_data = last.0.lock_ok().clone();
        match (&*held, last_data) {
            (Some(r), _) => summary_facts_from(&r.report, &r.data, pending, now),
            // no ScanReport is kept for a manual scan, so use what is cheap and true without one
            (None, Some(d)) => SummaryFacts {
                projects_at_risk: backup_check(&d.projects, &d.files, &home_dir(), now).iter().filter(|i| i.risk == Risk::AtRisk).count(),
                rules_waiting: pending,
                disk_low: matches!(disk_status(&home_dir()).level, DiskLevel::Low | DiskLevel::Critical),
                ..Default::default()
            },
            (None, None) => SummaryFacts {
                rules_waiting: pending,
                disk_low: matches!(disk_status(&home_dir()).level, DiskLevel::Low | DiskLevel::Critical),
                ..Default::default()
            },
        }
    };
    // This week is used up whether or not there was something to say. Only this one field is
    // written, on the file as it is now: the user may have changed a switch while the facts above
    // were being gathered, and that must not be undone.
    let _ = update_settings(&settings_path(), |s| s.last_summary_week = Some(week_of(now)));
    match summary_text(&facts) {
        Some((title, body)) => {
            notify(&title, &body);
            Tick::SummarySent
        }
        None => Tick::SummaryQuiet,
    }
}
