#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nexus_core::*;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The scan currently running (at most one). Shared with the progress/cancel commands.
#[derive(Default)]
struct ScanState(Mutex<Option<Arc<ScanControl>>>);

#[derive(Serialize)]
struct ScanReport {
    files_scanned: usize,
    walk_ms: u128,
    hash_ms: u128,
    duplicates: DupeReport,
    duplicate_folders: Vec<FolderPair>,
    /// Folders actually scanned; the archive command only accepts files inside these.
    roots: Vec<PathBuf>,
    similar: Vec<SimilarGroup>,
    projects: Vec<Project>,
    secret_name_warnings: Vec<SecretWarning>,
}

fn cache_path() -> PathBuf {
    default_cache_path()
}

/// Read-only scan of folders the user picked. Paths are re-validated here:
/// the UI is not trusted to name arbitrary locations.
#[tauri::command]
async fn scan(
    paths: Vec<String>,
    state: tauri::State<'_, ScanState>,
) -> Result<ScanReport, String> {
    if paths.is_empty() {
        return Err("Choose at least one folder to scan.".into());
    }
    let mut roots = Vec::new();
    for p in &paths {
        let c = PathBuf::from(p)
            .canonicalize()
            .map_err(|_| format!("Not a readable folder: {p}"))?;
        if !c.is_dir() {
            return Err(format!("Not a folder: {p}"));
        }
        roots.push(c);
    }

    // One scan at a time: a second click must not start a competing scan.
    let ctl = Arc::new(ScanControl::new());
    {
        let mut slot = state.0.lock().unwrap();
        if slot.is_some() {
            return Err("A scan is already running.".into());
        }
        *slot = Some(Arc::clone(&ctl));
    }

    let ctl2 = Arc::clone(&ctl);
    let result = tauri::async_runtime::spawn_blocking(move || -> Result<ScanReport, String> {
        let mut cache = HashCache::open(&cache_path()).unwrap_or_else(|_| HashCache::memory());

        let t = Instant::now();
        let w = walk_with(&roots, &ScanOptions::default(), &ctl2).map_err(|_| "cancelled".to_string())?;
        let walk_ms = t.elapsed().as_millis();

        let t = Instant::now();
        let duplicates = match find_duplicates_with(&w.files, &mut cache, 1, &ctl2) {
            Ok(d) => d,
            Err(_) => {
                let _ = cache.flush(); // keep the hashes already computed
                return Err("cancelled".to_string());
            }
        };
        let hash_ms = t.elapsed().as_millis();

        ctl2.set_phase(Phase::Analyzing);
        let duplicate_folders = find_duplicate_folders(&w.files, &duplicates, &roots, 0.8, 3);
        let _ = cache.flush();
        ctl2.set_phase(Phase::Done);
        Ok(ScanReport {
            files_scanned: w.files.len(),
            walk_ms,
            hash_ms,
            duplicates,
            duplicate_folders,
            roots: roots.clone(),
            similar: find_similar(&w.files),
            projects: find_projects(&w.files, &w.git_roots),
            secret_name_warnings: find_secret_names(&w.files),
        })
    })
    .await;

    // Always free the slot, even if the worker panicked.
    *state.0.lock().unwrap() = None;
    result.map_err(|e| e.to_string())?
}

/// Latest counters of the running scan (cheap; the UI polls this).
#[tauri::command]
fn scan_progress(state: tauri::State<'_, ScanState>) -> Option<Progress> {
    state.0.lock().unwrap().as_ref().map(|c| c.snapshot())
}

/// Ask the running scan to stop. Safe to call when nothing is running.
#[tauri::command]
fn scan_cancel(state: tauri::State<'_, ScanState>) {
    if let Some(c) = state.0.lock().unwrap().as_ref() {
        c.cancel();
    }
}

/// Where moved files go. One fixed folder, never user- or UI-supplied, so the UI
/// cannot redirect files elsewhere. It lives outside the scanned folders.
fn archive_root() -> PathBuf {
    // Tests point this at a temp folder so they never touch the real ~/NEXUS_Archive.
    if let Some(p) = std::env::var_os("NEXUS_ARCHIVE_DIR_FOR_TESTS").filter(|_| cfg!(test)) {
        return canonical_or_self(&PathBuf::from(p));
    }
    canonical_or_self(&default_archive_dir())
}

fn to_paths(v: Vec<String>) -> Vec<PathBuf> {
    v.into_iter().map(PathBuf::from).collect()
}

/// Preview only: touches nothing.
#[tauri::command]
fn archive_preview(files: Vec<String>, roots: Vec<String>) -> ArchivePlan {
    let roots: Vec<PathBuf> = to_paths(roots)
        .into_iter()
        .filter_map(|r| r.canonicalize().ok())
        .collect();
    plan_archive(&to_paths(files), &roots, &archive_root())
}

/// Re-plans from scratch (never trusts a plan sent back from the UI), then moves.
#[tauri::command]
async fn archive_execute(files: Vec<String>, roots: Vec<String>) -> Result<ExecResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let roots: Vec<PathBuf> = to_paths(roots)
            .into_iter()
            .filter_map(|r| r.canonicalize().ok())
            .collect();
        let archive = archive_root();
        let plan = plan_archive(&to_paths(files), &roots, &archive);
        if plan.moves.is_empty() {
            return Err("Nothing valid to move.".to_string());
        }
        execute_archive(&plan, &archive)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn archive_batches() -> Vec<Journal> {
    list_batches(&archive_root())
}

#[tauri::command]
fn archive_undo(batch_id: String) -> Result<UndoResult, String> {
    undo_batch(&archive_root(), &batch_id)
}

/// Show a file in Finder (reveal, never open or run it).
#[tauri::command]
fn reveal_in_finder(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err("File no longer exists.".into());
    }
    reveal_in_file_manager(&p).map_err(|e| e.to_string())
}

// ---------- auto-organize rules ----------

fn rules_path() -> PathBuf {
    if let Some(p) = std::env::var_os("NEXUS_RULES_FILE_FOR_TESTS").filter(|_| cfg!(test)) {
        return PathBuf::from(p);
    }
    rules_file_path()
}

#[derive(Serialize)]
struct RulesState {
    rules: Vec<Rule>,
    /// Set when rules.json exists but is broken; the UI shows it instead of "no rules".
    error: Option<String>,
}

#[tauri::command]
fn rules_get() -> RulesState {
    match load_rules(&rules_path()) {
        Ok(set) => RulesState { rules: set.rules, error: None },
        Err(e) => RulesState { rules: vec![], error: Some(e) },
    }
}

/// Replaces the whole rule list. Validation of what a rule may do happens at planning time.
#[tauri::command]
fn rules_save(rules: Vec<Rule>) -> Result<(), String> {
    save_rules(&rules_path(), &RuleSet { rules })
}

/// Adds the (disabled) starter rules. Never overwrites existing rules.
#[tauri::command]
fn rules_add_examples() -> Result<RulesState, String> {
    let mut set = load_rules(&rules_path())?;
    for r in example_rules().rules {
        if !set.rules.iter().any(|x| x.name == r.name) {
            set.rules.push(r);
        }
    }
    save_rules(&rules_path(), &set)?;
    Ok(RulesState { rules: set.rules, error: None })
}

/// Reads the saved rules and plans from a fresh scan of the watched folders. The UI never
/// supplies a plan or a file list, so it cannot ask for anything the rules do not allow.
fn plan_from_disk() -> Result<RulePlan, String> {
    let set = load_rules(&rules_path())?;
    let roots: Vec<PathBuf> = set
        .rules
        .iter()
        .filter(|r| r.enabled)
        .map(|r| canonical_or_self(&expand_home(&r.watch)))
        .filter(|p| p.is_dir())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let files = if roots.is_empty() { Vec::new() } else { walk(&roots, &ScanOptions::default()).files };
    Ok(plan_rules(&set, &files, now_unix()))
}

#[tauri::command]
async fn rules_preview() -> Result<RulePlan, String> {
    tauri::async_runtime::spawn_blocking(plan_from_disk).await.map_err(|e| e.to_string())?
}

/// Applies a FRESH plan (re-planned now, not the one the user previewed), so a stale
/// preview can never move files that changed since. Refuses while any rule has problems.
#[tauri::command]
async fn rules_apply() -> Result<ExecResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let plan = plan_from_disk()?;
        if !plan.rule_errors.is_empty() {
            return Err(format!("Fix the rule problems first: {}", plan.rule_errors.join("; ")));
        }
        if plan.moves.is_empty() {
            return Err("Nothing to move.".to_string());
        }
        execute_rule_plan(&plan, &archive_root())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Native folder picker. Returns the folders the user selected (possibly none).
#[tauri::command]
async fn pick_folders() -> Vec<String> {
    rfd::AsyncFileDialog::new()
        .set_title("Choose folders to scan (read-only)")
        .pick_folders()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|h| h.path().to_string_lossy().into_owned())
        .collect()
}

/// Builds the app with every command registered. `main` and the tests share this, so
/// the tests exercise the same IPC surface the UI uses.
fn builder<R: tauri::Runtime>() -> tauri::Builder<R> {
    tauri::Builder::<R>::new()
        .manage(ScanState::default())
        .invoke_handler(tauri::generate_handler![
            scan, scan_progress, scan_cancel, pick_folders, archive_preview, archive_execute, archive_batches, archive_undo,
            reveal_in_finder, rules_get, rules_save, rules_add_examples, rules_preview, rules_apply
        ])
}

fn main() {
    builder::<tauri::Wry>()
        .run(tauri::generate_context!())
        .expect("error while running NEXUS");
}

#[cfg(test)]
mod tests {
    //! These drive the real commands through Tauri's IPC layer (mock runtime), the same
    //! path the UI uses, so a broken command name, argument name or result shape fails here.
    use super::*;
    use serde_json::{json, Value};
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
    use tauri::webview::InvokeRequest;
    use tauri::{ipc::CallbackFn, Manager, WebviewWindowBuilder};

    /// Env vars are process-wide, so every test that sets one takes this lock.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn app() -> tauri::App<MockRuntime> {
        let b = mock_builder()
            .manage(ScanState::default())
            .invoke_handler(tauri::generate_handler![
                scan, scan_progress, scan_cancel, archive_preview, archive_execute,
                archive_batches, archive_undo, reveal_in_finder, rules_get, rules_save,
                rules_add_examples, rules_preview, rules_apply
            ]);
        b.build(mock_context(noop_assets())).expect("build app")
    }

    fn call(app: &tauri::App<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
        let w = app.get_webview_window("main").unwrap_or_else(|| {
            WebviewWindowBuilder::new(app, "main", Default::default()).build().unwrap()
        });
        tauri::test::get_ipc_response(
            &w,
            InvokeRequest {
                cmd: cmd.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: tauri::ipc::InvokeBody::Json(body),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            },
        )
        .map(|r| r.deserialize::<Value>().unwrap())
    }

    fn write(dir: &std::path::Path, rel: &str, data: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    #[test]
    fn scan_returns_every_field_the_ui_reads() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a/one.txt", b"identical");
        write(d.path(), "b/two.txt", b"identical");
        let app = app();
        let r = call(&app, "scan", json!({ "paths": [d.path()] })).expect("scan ok");
        // Same field names as app/src/types.ts ScanReport:
        for k in ["files_scanned", "walk_ms", "hash_ms", "duplicates", "duplicate_folders",
                  "roots", "similar", "projects", "secret_name_warnings"] {
            assert!(r.get(k).is_some(), "missing `{k}` in scan result: {r}");
        }
        let g = &r["duplicates"]["groups"][0];
        for k in ["hash", "size", "paths", "wasted_bytes", "noise"] {
            assert!(g.get(k).is_some(), "missing `{k}` in duplicate group: {g}");
        }
        assert_eq!(r["duplicates"]["groups"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn scan_rejects_empty_and_missing_folders_with_readable_errors() {
        let app = app();
        let e = call(&app, "scan", json!({ "paths": [] })).unwrap_err();
        assert!(e.to_string().contains("at least one folder"), "{e}");
        let e = call(&app, "scan", json!({ "paths": ["/definitely/not/here"] })).unwrap_err();
        assert!(e.to_string().contains("Not a readable folder"), "{e}");
    }

    #[test]
    fn progress_is_null_when_idle_and_cancel_is_harmless() {
        let app = app();
        assert_eq!(call(&app, "scan_progress", json!({})).unwrap(), Value::Null);
        call(&app, "scan_cancel", json!({})).expect("cancel with nothing running must not fail");
    }

    #[test]
    fn a_second_scan_slot_is_refused_and_slot_is_freed_afterwards() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "x.txt", b"x");
        let app = app();
        // Occupy the slot as if a scan were running.
        *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
        let e = call(&app, "scan", json!({ "paths": [d.path()] })).unwrap_err();
        assert!(e.to_string().contains("already running"), "{e}");
        // Free it; a normal scan works and leaves the slot empty again.
        *app.state::<ScanState>().0.lock().unwrap() = None;
        call(&app, "scan", json!({ "paths": [d.path()] })).expect("scan ok");
        assert!(app.state::<ScanState>().0.lock().unwrap().is_none(), "slot must be freed");
    }

    #[test]
    fn archive_preview_execute_history_undo_round_trip_through_ipc() {
        // The archive folder is fixed in production (the UI cannot choose it); under test
        // it is redirected to a temp folder so ~/NEXUS_Archive is never touched.
        let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap().join("scan");
        let arch = d.path().canonicalize().unwrap().join("archive");
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var("NEXUS_ARCHIVE_DIR_FOR_TESTS", &arch);
        write(&root, "keep/a.txt", b"alpha");
        write(&root, "keep/b.txt", b"beta");
        let files = json!([root.join("keep/a.txt"), root.join("keep/b.txt")]);
        let roots = json!([root]);
        let app = app();

        let pv = call(&app, "archive_preview", json!({ "files": files, "roots": roots })).unwrap();
        assert_eq!(pv["moves"].as_array().unwrap().len(), 2);
        assert!(root.join("keep/a.txt").exists(), "preview must not move anything");

        let ex = call(&app, "archive_execute", json!({ "files": files, "roots": roots })).unwrap();
        assert_eq!(ex["moved"], 2);
        let id = ex["batch_id"].as_str().unwrap().to_string();
        assert!(!root.join("keep/a.txt").exists());

        let hist = call(&app, "archive_batches", json!({})).unwrap();
        assert!(hist.as_array().unwrap().iter().any(|b| b["batch_id"] == id.as_str()));

        let un = call(&app, "archive_undo", json!({ "batchId": id })).unwrap();
        assert_eq!(un["restored"], 2);
        assert_eq!(std::fs::read(root.join("keep/a.txt")).unwrap(), b"alpha");
        assert_eq!(std::fs::read(root.join("keep/b.txt")).unwrap(), b"beta");
    }

    #[test]
    fn archive_refuses_files_outside_the_chosen_folders() {
        let inside = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "secret.txt", b"keep me");
        let f = outside.path().canonicalize().unwrap().join("secret.txt");
        let app = app();
        let e = call(
            &app,
            "archive_execute",
            json!({ "files": [f], "roots": [inside.path()] }),
        )
        .unwrap_err();
        assert!(e.to_string().contains("Nothing valid"), "{e}");
        assert!(f.exists());
    }

    // ---------- rules ----------

    /// Points the rules file and archive at a fresh temp dir.
    fn rules_env() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir, PathBuf) {
        let g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        std::env::set_var("NEXUS_RULES_FILE_FOR_TESTS", root.join("rules.json"));
        std::env::set_var("NEXUS_ARCHIVE_DIR_FOR_TESTS", root.join("archive"));
        (g, d, root)
    }

    fn pdf_rule(watch: &std::path::Path, to: &std::path::Path, enabled: bool) -> Value {
        json!({ "name": "PDFs", "enabled": enabled, "watch": watch, "extensions": ["pdf"],
                "name_contains": [], "older_than_days": null, "min_size_mb": null, "move_to": to })
    }

    #[test]
    fn rules_get_save_roundtrip_and_examples_never_overwrite() {
        let (_g, _d, root) = rules_env();
        let app = app();
        let r = call(&app, "rules_get", json!({})).unwrap();
        assert_eq!(r["rules"], json!([]));
        assert!(r["error"].is_null());

        let mine = pdf_rule(&root.join("W"), &root.join("X"), true);
        call(&app, "rules_save", json!({ "rules": [mine.clone()] })).unwrap();
        let r = call(&app, "rules_get", json!({})).unwrap();
        assert_eq!(r["rules"][0]["name"], "PDFs");

        let r = call(&app, "rules_add_examples", json!({})).unwrap();
        let names: Vec<_> = r["rules"].as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names[0], "PDFs", "existing rule kept");
        assert!(names.contains(&"Old installers".to_string()));
        assert!(r["rules"].as_array().unwrap().iter().skip(1).all(|x| x["enabled"] == false), "examples are off");
        // Adding examples twice must not duplicate.
        let again = call(&app, "rules_add_examples", json!({})).unwrap();
        assert_eq!(again["rules"].as_array().unwrap().len(), names.len());
    }

    #[test]
    fn a_broken_rules_file_is_reported_not_treated_as_no_rules() {
        let (_g, _d, root) = rules_env();
        std::fs::write(root.join("rules.json"), "{ nope").unwrap();
        let app = app();
        let r = call(&app, "rules_get", json!({})).unwrap();
        assert!(r["error"].as_str().unwrap().contains("not valid"), "{r}");
        assert!(call(&app, "rules_apply", json!({})).is_err(), "must not apply with a broken file");
    }

    #[test]
    fn rules_preview_apply_and_undo_through_ipc() {
        let (_g, _d, root) = rules_env();
        let (watch, dest) = (root.join("W"), root.join("Sorted"));
        write(&watch, "a.pdf", b"alpha");
        write(&watch, "keep.txt", b"text");
        let app = app();
        call(&app, "rules_save", json!({ "rules": [pdf_rule(&watch, &dest, true)] })).unwrap();

        let pv = call(&app, "rules_preview", json!({})).unwrap();
        assert_eq!(pv["moves"].as_array().unwrap().len(), 1, "{pv}");
        for k in ["batch_id", "moves", "skipped", "rule_errors", "total_bytes"] {
            assert!(pv.get(k).is_some(), "missing `{k}`: {pv}");
        }
        assert!(watch.join("a.pdf").exists() && !dest.exists(), "preview must not move anything");

        let ex = call(&app, "rules_apply", json!({})).unwrap();
        assert_eq!(ex["moved"], 1);
        assert!(!watch.join("a.pdf").exists() && dest.join("a.pdf").exists());
        assert!(watch.join("keep.txt").exists());

        let hist = call(&app, "archive_batches", json!({})).unwrap();
        assert_eq!(hist[0]["label"], "Rules: PDFs");
        let id = ex["batch_id"].as_str().unwrap();
        let un = call(&app, "archive_undo", json!({ "batchId": id })).unwrap();
        assert_eq!(un["restored"], 1);
        assert_eq!(std::fs::read(watch.join("a.pdf")).unwrap(), b"alpha");
    }

    #[test]
    fn disabled_rules_and_unsafe_rules_move_nothing_through_ipc() {
        let (_g, _d, root) = rules_env();
        let watch = root.join("W");
        write(&watch, "a.pdf", b"1");
        let app = app();
        // disabled -> nothing to move
        call(&app, "rules_save", json!({ "rules": [pdf_rule(&watch, &root.join("X"), false)] })).unwrap();
        let e = call(&app, "rules_apply", json!({})).unwrap_err();
        assert!(e.to_string().contains("Nothing to move"), "{e}");
        // "move everything" rule is a rule problem and blocks the whole apply
        let all = json!({ "name": "All", "enabled": true, "watch": watch, "extensions": [], "name_contains": [],
                          "older_than_days": null, "min_size_mb": null, "move_to": root.join("X") });
        call(&app, "rules_save", json!({ "rules": [all] })).unwrap();
        let e = call(&app, "rules_apply", json!({})).unwrap_err();
        assert!(e.to_string().contains("Fix the rule problems"), "{e}");
        assert!(watch.join("a.pdf").exists());
    }

    #[test]
    fn unknown_command_is_an_error_not_a_panic() {
        let app = app();
        assert!(call(&app, "no_such_command", json!({})).is_err());
    }
}
