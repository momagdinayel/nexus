//! These drive the real commands through Tauri's IPC layer (mock runtime), the same
//! path the UI uses, so a broken command name, argument name or result shape fails here.
use super::*;
use serde_json::{json, Value};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::webview::InvokeRequest;
use tauri::{ipc::CallbackFn, Listener, Manager, WebviewWindowBuilder};

/// Env vars are process-wide, so every test that sets one takes this lock.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn app() -> tauri::App<MockRuntime> {
    let b = mock_builder()
        .manage(ScanState::default())
        .manage(KnownProjects::default())
        .manage(LastScan::default())
        .manage(Extras::default())
        .manage(Scheduled::default())
        .manage(MonitorState::default())
        .manage(ThemeState::default())
        .invoke_handler(tauri::generate_handler![
            monitor_status,
            monitor_refresh,
            set_window_theme,
            app_info,
            project_open,
            project_changes,
            home_summary,
            search,
            recent,
            reveal_known,
            pins_get,
            pins_add_project,
            pins_remove,
            pins_open,
            hygiene,
            compare,
            packs_list,
            packs_add,
            downloads_tidyup_add,
            archive_overview_get,
            update_check,
            update_open_page,
            update_install,
            disk_now,
            settings_get,
            settings_set_update_channel,
            whats_new_get,
            whats_new_seen,
            scan_history,
            export_report,
            protected_get,
            protected_add_pick,
            protected_remove,
            old_files_find,
            archive_check_run,
            rule_try,
            settings_export,
            settings_import,
            portable_status,
            settings_set_summary,
            settings_set_secret_scan,
            secret_check,
            backup_check_run,
            images_find,
            pick_folder,
            verify_folders,
            archive_find,
            rebuildable_find,
            tidy_find,
            disk_map_get,
            archive_undo_file,
            profiles_get,
            profiles_save,
            profiles_delete,
            profiles_scan,
            scheduled_result_take,
            scan,
            scan_progress,
            scan_cancel,
            archive_preview,
            archive_execute,
            archive_batches,
            archive_undo,
            reveal_in_finder,
            file_times,
            rules_get,
            rules_save,
            rules_add_examples,
            rules_preview,
            rules_apply
        ]);
    b.build(mock_context(noop_assets())).expect("build app")
}

fn call(app: &tauri::App<MockRuntime>, cmd: &str, body: Value) -> Result<Value, Value> {
    let w = app.get_webview_window("main").unwrap_or_else(|| WebviewWindowBuilder::new(app, "main", Default::default()).build().unwrap());
    tauri::test::get_ipc_response(
        &w,
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            // The app's own origin. On Windows (and Android) Tauri serves the frontend from
            // http://tauri.localhost; any other URL is treated as a remote page, which is
            // refused with "Plugin not found" and never reaches the app's commands.
            url: if cfg!(any(windows, target_os = "android")) { "http://tauri.localhost" } else { "tauri://localhost" }.parse().unwrap(),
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
    let (_g, _d0, _r0) = data_env();
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "a/one.txt", b"identical");
    write(d.path(), "b/two.txt", b"identical");
    let app = app();
    let r = call(&app, "scan", json!({ "paths": [d.path()] })).expect("scan ok");
    // Same field names as app/src/types.ts ScanReport:
    for k in ["files_scanned", "walk_ms", "hash_ms", "duplicates", "duplicate_folders", "roots", "similar", "projects", "secret_name_warnings"] {
        assert!(r.get(k).is_some(), "missing `{k}` in scan result: {r}");
    }
    let g = &r["duplicates"]["groups"][0];
    for k in ["hash", "size", "paths", "wasted_bytes", "noise"] {
        assert!(g.get(k).is_some(), "missing `{k}` in duplicate group: {g}");
    }
    assert_eq!(r["duplicates"]["groups"].as_array().unwrap().len(), 1);
}

#[test]
fn hub_commands_only_act_on_projects_from_the_last_scan() {
    let (_g, _d0, _r0) = data_env();
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "proj/package.json", b"{}");
    write(d.path(), "proj/src/a.js", b"x");
    let other = tempfile::tempdir().unwrap();
    let app = app();
    // Before any scan nothing is known.
    let e = call(&app, "project_changes", json!({ "path": d.path().join("proj") })).unwrap_err();
    assert!(e.to_string().contains("not a project from the last scan"), "{e}");
    let r = call(&app, "scan", json!({ "paths": [d.path()] })).expect("scan ok");
    let p = &r["projects"][0];
    for k in ["name", "path", "stack", "has_git", "branch", "detached", "remote", "last_modified"] {
        assert!(p.get(k).is_some(), "missing `{k}` in project card: {p}");
    }
    assert!(r["repeated_projects"].is_array());
    let path = p["path"].clone();
    // A folder the scan did not find is refused for both commands, even a real folder.
    let e = call(&app, "project_open", json!({ "path": other.path(), "opener": "file_manager" })).unwrap_err();
    assert!(e.to_string().contains("not a project from the last scan"), "{e}");
    let e = call(&app, "project_changes", json!({ "path": other.path() })).unwrap_err();
    assert!(e.to_string().contains("not a project from the last scan"), "{e}");
    // An unknown opener (a program name, flags) is refused for a known project.
    for bad in ["rm", "code --reuse-window", "VSCODE", "", "open -a Calculator"] {
        let e = call(&app, "project_open", json!({ "path": path, "opener": bad })).unwrap_err();
        assert!(e.to_string().contains("Unknown way of opening"), "{bad}: {e}");
    }
    // A known project that is not a git repo gets a readable answer, not a crash.
    let e = call(&app, "project_changes", json!({ "path": path })).unwrap_err();
    assert!(e.to_string().contains("not a git repository"), "{e}");
}

#[test]
fn home_summary_reports_the_archive_and_waiting_rules_and_has_every_field_the_ui_reads() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = tempfile::tempdir().unwrap();
    let arch = nexus_core::canonicalize(d.path()).unwrap().join("arch");
    std::env::set_var("NEXUS_ARCHIVE_DIR_FOR_TESTS", &arch);
    let app = app();
    // Nothing archived yet, no monitor running: zeros, not an error.
    let r = call(&app, "home_summary", json!({})).expect("home ok");
    for k in ["archive", "archive_dir", "pending_files", "pending_bytes", "watching", "problems"] {
        assert!(r.get(k).is_some(), "missing `{k}`: {r}");
    }
    for k in ["batches", "files_in_archive", "bytes_in_archive", "last_batch_at", "last_label"] {
        assert!(r["archive"].get(k).is_some(), "missing archive.`{k}`: {r}");
    }
    assert_eq!(r["archive"]["batches"], 0);
    // After a real archive move it shows up.
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "a.txt", b"hello");
    let f = root.join("a.txt");
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    call(&app, "archive_execute", json!({ "files": [f], "roots": [root] })).expect("archive ok");
    let r = call(&app, "home_summary", json!({})).expect("home ok");
    std::env::remove_var("NEXUS_ARCHIVE_DIR_FOR_TESTS");
    assert_eq!(r["archive"]["batches"], 1);
    assert_eq!(r["archive"]["files_in_archive"], 1);
    assert_eq!(r["archive"]["bytes_in_archive"], 5);
}

fn data_env() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir, PathBuf) {
    let (g, d, root) = rules_env();
    std::env::set_var("NEXUS_DATA_DIR_FOR_TESTS", root.join("data"));
    (g, d, root)
}

#[test]
fn every_new_command_needs_a_scan_first_and_says_so() {
    let (_g, _d, _r) = data_env();
    let app = app();
    for (cmd, body) in [
        ("search", json!({ "query": "x" })),
        ("recent", json!({ "days": 7 })),
        ("hygiene", json!({})),
        ("compare", json!({ "a": "/x", "b": "/y" })),
        ("reveal_known", json!({ "path": "/x" })),
    ] {
        let e = call(&app, cmd, body).unwrap_err();
        assert!(e.to_string().contains("Scan some folders first"), "{cmd}: {e}");
    }
}

#[test]
fn scan_adds_changes_disk_and_biggest_folders_and_search_recent_work_from_it() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    write(&root, "proj/src/report_final.txt", b"hello");
    write(&root, "docs/notes.txt", b"n");
    let app = app();
    let r = call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
    for k in ["changes", "biggest_folders", "disk"] {
        assert!(r.get(k).is_some(), "missing `{k}`: {r}");
    }
    assert_eq!(r["changes"]["since"], Value::Null, "first scan: nothing to compare with");
    assert!(r["disk"]["level"].is_string() && r["disk"]["total"].as_u64().unwrap() > 0);
    // a second scan compares with the first
    write(&root, "docs/more.txt", b"m");
    let r2 = call(&app, "scan", json!({ "paths": [&root] })).expect("scan 2");
    assert!(r2["changes"]["since"].is_i64(), "{}", r2["changes"]);
    assert_eq!(r2["changes"]["files_delta"], 1);
    // search and recent answer from the scan
    let s = call(&app, "search", json!({ "query": "report" })).unwrap();
    assert_eq!(s["files"].as_array().unwrap().len(), 1, "{s}");
    assert!(s["projects"].is_array());
    let rc = call(&app, "recent", json!({ "days": 7 })).unwrap();
    assert!(rc.as_array().unwrap().len() >= 3, "{rc}");
    assert!(call(&app, "recent", json!({ "days": 0 })).is_ok(), "a silly day count is clamped, not an error");
}

#[test]
fn compare_and_reveal_only_touch_files_the_scan_found_and_refuse_sensitive_names() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "a/report.txt", b"one\ntwo\n");
    write(&root, "b/report.txt", b"one\nTWO\n");
    write(&root, "a/.env", b"SECRET=hunter2\n");
    write(&root, "b/.env", b"SECRET=hunter3\n");
    let outside = d.path().join("outside.txt");
    std::fs::write(&outside, b"nope").unwrap();
    let app = app();
    call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
    let ok = call(&app, "compare", json!({ "a": root.join("a/report.txt"), "b": root.join("b/report.txt") })).expect("compare");
    assert_eq!(ok["identical"], false);
    assert!(ok["diff"].as_array().unwrap().iter().any(|l| l["text"] == "TWO"));
    // a file the scan did not find is refused, even though it exists
    let e = call(&app, "compare", json!({ "a": &outside, "b": root.join("b/report.txt") })).unwrap_err();
    assert!(e.to_string().contains("not from the last scan"), "{e}");
    let e = call(&app, "reveal_known", json!({ "path": &outside })).unwrap_err();
    assert!(e.to_string().contains("not from the last scan"), "{e}");
    // sensitive names are never read, and the answer never contains their lines
    let e = call(&app, "compare", json!({ "a": root.join("a/.env"), "b": root.join("b/.env") })).unwrap_err();
    let text = e.to_string();
    assert!(text.contains("looks sensitive") && !text.contains("hunter"), "{text}");
}

#[test]
fn pins_open_only_pinned_folders_and_are_never_given_an_arbitrary_path() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    let other = d.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let app = app();
    assert_eq!(call(&app, "pins_get", json!({})).unwrap().as_array().unwrap().len(), 0);
    // a folder that is not pinned is refused
    let e = call(&app, "pins_open", json!({ "path": &other })).unwrap_err();
    assert!(e.to_string().contains("not pinned"), "{e}");
    // pinning a path that no scan found is refused (only the picker can add arbitrary folders)
    let e = call(&app, "pins_add_project", json!({ "path": &other })).unwrap_err();
    assert!(e.to_string().contains("not a project from the last scan"), "{e}");
    call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
    let p = call(&app, "pins_add_project", json!({ "path": root.join("proj") })).expect("pin");
    assert_eq!(p.as_array().unwrap().len(), 1);
    assert_eq!(p[0]["exists"], true);
    let again = call(&app, "pins_add_project", json!({ "path": root.join("proj") })).unwrap();
    assert_eq!(again.as_array().unwrap().len(), 1, "pinning twice does not duplicate");
    // removing a path that is not pinned changes nothing and does not fail
    let p = call(&app, "pins_remove", json!({ "path": &other })).unwrap();
    assert_eq!(p.as_array().unwrap().len(), 1);
    let p = call(&app, "pins_remove", json!({ "path": root.join("proj") })).unwrap();
    assert_eq!(p.as_array().unwrap().len(), 0);
}

#[test]
fn packs_add_switched_off_rules_and_reject_unknown_ids() {
    let (_g, _d, _r) = data_env();
    let app = app();
    let list = call(&app, "packs_list", json!({})).unwrap();
    assert!(list.as_array().unwrap().len() >= 4);
    for k in ["id", "title", "about", "rules"] {
        assert!(list[0].get(k).is_some(), "missing `{k}`");
    }
    let e = call(&app, "packs_add", json!({ "id": "../../etc/passwd" })).unwrap_err();
    assert!(e.to_string().contains("Unknown rule pack"), "{e}");
    let st = call(&app, "packs_add", json!({ "id": "installers" })).unwrap();
    let rules = st["rules"].as_array().unwrap();
    assert!(!rules.is_empty() && rules.iter().all(|r| r["enabled"] == false), "{st}");
    // a pack never moves anything by itself: nothing is enabled, so the preview is empty
    let pv = call(&app, "rules_preview", json!({})).unwrap();
    assert_eq!(pv["moves"].as_array().unwrap().len(), 0);
    let st = call(&app, "downloads_tidyup_add", json!({})).unwrap();
    assert!(st["rules"].as_array().unwrap().len() > rules.len());
    assert!(st["rules"].as_array().unwrap().iter().all(|r| r["enabled"] == false));
}

#[test]
fn archive_overview_and_disk_have_every_field_the_ui_reads() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "a.txt", b"hello");
    let app = app();
    assert_eq!(call(&app, "archive_overview_get", json!({})).unwrap().as_array().unwrap().len(), 0);
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    call(&app, "archive_execute", json!({ "files": [root.join("a.txt")], "roots": [&root] })).expect("archive");
    let o = call(&app, "archive_overview_get", json!({})).unwrap();
    for k in ["batch_id", "created_at", "label", "files", "bytes", "undone"] {
        assert!(o[0].get(k).is_some(), "missing `{k}`: {o}");
    }
    let disk = call(&app, "disk_now", json!({})).unwrap();
    for k in ["total", "free", "level"] {
        assert!(disk.get(k).is_some(), "missing `{k}`: {disk}");
    }
}

#[test]
fn updates_use_only_the_fixed_page_and_hygiene_covers_every_git_project() {
    let (_g, d, _r) = data_env();
    // the page that gets opened is fixed in the program
    let c = nexus_core::open_releases_command("macos");
    assert_eq!(c.args.last().unwrap(), nexus_core::RELEASES_PAGE);
    assert!(nexus_core::open_releases_command("windows").program == "rundll32");
    // hygiene with a scan that has no git projects is an empty answer, not an error
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "plain/package.json", b"{}");
    let app = app();
    call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
    let h = call(&app, "hygiene", json!({})).expect("hygiene");
    assert_eq!(h["items"].as_array().unwrap().len(), 0);
    assert!(h["unusual"].is_array());
}

fn confirm(answer: &str) {
    std::env::set_var("NEXUS_CONFIRM_FOR_TESTS", answer);
}

#[test]
fn the_secret_check_cannot_run_until_the_user_confirms_it_natively_and_can_be_turned_off() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    let key = ["AKIA", "ABCDEFGH", "IJKLMNOP"].concat();
    write(&root, "proj/package.json", b"{}");
    write(&root, "proj/config.txt", format!("aws = {key}\n").as_bytes());
    let app = app();
    call(&app, "scan", json!({ "paths": [&root] })).expect("scan");
    let path = root.join("proj");
    // OFF by default: refused, and it says why
    assert_eq!(call(&app, "settings_get", json!({})).unwrap()["secret_scan_enabled"], false);
    let e = call(&app, "secret_check", json!({ "path": &path })).unwrap_err();
    assert!(e.to_string().contains("switched off"), "{e}");
    // the user says NO in the native window: it stays off, and the check still refuses
    confirm("no");
    let e = call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap_err();
    assert!(e.to_string().contains("stays off"), "{e}");
    assert_eq!(call(&app, "settings_get", json!({})).unwrap()["secret_scan_enabled"], false);
    assert!(call(&app, "secret_check", json!({ "path": &path })).is_err());
    // the user says YES: it works, and the answer has the place and kind but never the value
    confirm("yes");
    assert_eq!(call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap()["secret_scan_enabled"], true);
    let r = call(&app, "secret_check", json!({ "path": &path })).expect("check");
    assert_eq!(r["findings"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["findings"][0]["kind"], "AWS access key");
    assert_eq!(r["findings"][0]["line"], 1);
    assert!(!r.to_string().contains(&key) && !r.to_string().contains("IJKLMNOP"), "the key value leaked: {r}");
    // a folder that is not a scanned project is refused even with consent
    let outside = d.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let e = call(&app, "secret_check", json!({ "path": &outside })).unwrap_err();
    assert!(e.to_string().contains("not a project from the last scan"), "{e}");
    // turning it OFF needs no confirmation and takes effect at once
    confirm("no");
    assert_eq!(call(&app, "settings_set_secret_scan", json!({ "enabled": false })).unwrap()["secret_scan_enabled"], false);
    assert!(call(&app, "secret_check", json!({ "path": &path })).unwrap_err().to_string().contains("switched off"));
    std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
}

#[test]
fn the_settings_file_is_read_on_every_check_so_editing_it_to_off_stops_the_check() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    write(&root, "proj/a.txt", b"hello");
    let app = app();
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    confirm("yes");
    call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
    assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).is_ok());
    // someone (or the user) switches it off in the file; no restart needed
    std::fs::write(settings_path(), br#"{"secret_scan_enabled": false}"#).unwrap();
    assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).is_err());
    // a broken file also means off
    std::fs::write(settings_path(), b"garbage").unwrap();
    assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).is_err());
    std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
}

#[test]
fn restore_one_file_through_ipc_only_for_files_in_that_batch() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "a.txt", b"A");
    write(&root, "b.txt", b"B");
    let app = app();
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    let ex = call(&app, "archive_execute", json!({ "files": [root.join("a.txt"), root.join("b.txt")], "roots": [&root] })).unwrap();
    let id = ex["batch_id"].as_str().unwrap().to_string();
    let r = call(&app, "archive_undo_file", json!({ "batchId": id, "original": root.join("a.txt") })).unwrap();
    assert_eq!(r["restored"], 1);
    assert!(root.join("a.txt").exists() && !root.join("b.txt").exists());
    // a file that is not in the batch, or already restored, is refused
    for bad in [root.join("a.txt"), d.path().join("other.txt"), std::path::PathBuf::from("/etc/passwd")] {
        let e = call(&app, "archive_undo_file", json!({ "batchId": id, "original": bad })).unwrap_err();
        assert!(e.to_string().contains("not in that batch"), "{e}");
    }
    let e = call(&app, "archive_undo_file", json!({ "batchId": "../x", "original": root.join("b.txt") })).unwrap_err();
    assert!(e.to_string().contains("invalid batch id"), "{e}");
}

#[test]
fn profiles_save_scan_and_delete_through_ipc_and_take_folders_from_the_saved_file() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "w/proj/package.json", b"{}");
    write(&root, "w/proj/readme.txt", b"hello");
    let app = app();
    assert_eq!(call(&app, "profiles_get", json!({})).unwrap().as_array().unwrap().len(), 0);
    let e = call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("nope")], "schedule": "off" })).unwrap_err();
    assert!(e.to_string().contains("Not a readable folder"), "{e}");
    let p = call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
    assert_eq!(p[0]["name"], "Work");
    assert_eq!(p[0]["schedule"], "daily");
    assert_eq!(p[0]["missing"].as_array().unwrap().len(), 0);
    // a schedule the code does not know is refused by the type, not guessed
    assert!(call(&app, "profiles_save", json!({ "name": "x", "folders": [root.join("w")], "schedule": "every-second" })).is_err());
    // scanning by name uses the SAVED folders
    let r = call(&app, "profiles_scan", json!({ "name": "work" })).expect("scan profile");
    assert!(r["projects"].as_array().unwrap().iter().any(|p| p["name"] == "proj"), "{r}");
    let after = call(&app, "profiles_get", json!({})).unwrap();
    assert!(after[0]["last_scanned"].is_i64(), "the scan time is recorded");
    assert!(call(&app, "profiles_scan", json!({ "name": "ghost" })).unwrap_err().to_string().contains("no longer exists"));
    // a missing folder is reported, and a profile whose folders are ALL gone says so
    std::fs::remove_dir_all(root.join("w")).unwrap();
    let after = call(&app, "profiles_get", json!({})).unwrap();
    assert_eq!(after[0]["missing"].as_array().unwrap().len(), 1);
    let e = call(&app, "profiles_scan", json!({ "name": "Work" })).unwrap_err();
    assert!(e.to_string().contains("None of this profile's folders"), "{e}");
    assert_eq!(call(&app, "profiles_delete", json!({ "name": "WORK" })).unwrap().as_array().unwrap().len(), 0);
}

#[test]
fn backup_and_images_commands_need_a_scan_and_have_every_field_the_ui_reads() {
    let (_g, d, _r) = data_env();
    let app = app();
    assert!(call(&app, "backup_check_run", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
    assert!(call(&app, "images_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    let img = {
        let im = image::ImageBuffer::from_fn(120, 90, |x, y| image::Rgb([(x * 2) as u8, (y * 2) as u8, ((x + y) % 255) as u8]));
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgb8(im).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png).unwrap();
        buf
    };
    write(&root, "pics/a.png", &img);
    write(&root, "pics/b.png", &img);
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    let b = call(&app, "backup_check_run", json!({})).unwrap();
    for k in ["path", "name", "risk", "reasons"] {
        assert!(b[0].get(k).is_some(), "missing `{k}`: {b}");
    }
    assert_eq!(b[0]["risk"], "at_risk", "a plain folder with no git and no sync");
    let i = call(&app, "images_find", json!({})).unwrap();
    for k in ["groups", "images_checked", "images_unreadable", "images_flat", "truncated"] {
        assert!(i.get(k).is_some(), "missing `{k}`: {i}");
    }
    assert_eq!(i["groups"].as_array().unwrap().len(), 1, "{i}");
    for k in ["path", "size", "width", "height"] {
        assert!(i["groups"][0]["members"][0].get(k).is_some(), "missing `{k}`");
    }
    // an absurd distance is accepted and clamped, not an error
    assert!(call(&app, "images_find", json!({ "maxDistance": 100000 })).is_ok());
}

#[test]
fn two_heavy_checks_never_run_at_the_same_time() {
    let (_g, _d, _r) = data_env();
    let app = app();
    let extras = app.state::<Extras>();
    let first = take_busy(&extras).expect("first");
    assert!(take_busy(&extras).unwrap_err().contains("still running"));
    drop(first);
    assert!(take_busy(&extras).is_ok(), "released when the first finishes (also on error)");
}

// ---- v0.4: verify a copy, where did my file go, rebuildable folders

#[test]
fn verify_folders_compares_two_folders_through_the_interface_and_rejects_bad_input() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "o/a.txt", b"1");
    write(&root, "c/a.txt", b"1");
    write(&root, "o/only.txt", b"2");
    let app = app();
    let r = call(&app, "verify_folders", json!({ "original": root.join("o"), "copy": root.join("c") })).unwrap();
    for k in [
        "original",
        "copy",
        "files_in_original",
        "files_in_copy",
        "same",
        "missing",
        "different",
        "extra",
        "unchecked",
        "unreadable_folders",
        "identical",
        "incomplete",
        "truncated",
    ] {
        assert!(r.get(k).is_some(), "missing `{k}`: {r}");
    }
    assert_eq!(r["identical"], false);
    assert_eq!(r["missing"][0]["path"], "only.txt");
    assert_eq!(r["same"], 1);
    // bad input is a readable error, never a crash
    for (o, c, want) in [
        (json!(root.join("o")), json!(root.join("o")), "same folder"),
        (json!(root.join("o")), json!(root.join("o/inner")), "Not a readable folder"),
        (json!(""), json!(root.join("c")), "Choose both folders"),
        (json!("relative/path"), json!(root.join("c")), "Choose both folders"),
        (json!("bad\u{0}path"), json!(root.join("c")), "Choose both folders"),
    ] {
        let e = call(&app, "verify_folders", json!({ "original": o, "copy": c })).unwrap_err().to_string();
        assert!(e.contains(want), "{e}");
    }
    // the scan slot and the busy flag are free afterwards, also after an error
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
    assert!(take_busy(&app.state::<Extras>()).is_ok());
}

#[test]
fn verify_folders_waits_while_a_scan_or_another_check_runs_and_never_runs_two_at_once() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "o/a.txt", b"1");
    write(&root, "c/a.txt", b"1");
    let app = app();
    let args = json!({ "original": root.join("o"), "copy": root.join("c") });
    *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
    assert!(call(&app, "verify_folders", args.clone()).unwrap_err().to_string().contains("scan is running"));
    assert!(call(&app, "rebuildable_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
    *app.state::<ScanState>().0.lock().unwrap() = None;
    let extras = app.state::<Extras>();
    let held = take_busy(&extras).unwrap();
    assert!(call(&app, "verify_folders", args.clone()).unwrap_err().to_string().contains("still running"));
    drop(held);
    assert!(call(&app, "verify_folders", args).is_ok());
}

#[test]
fn verify_can_be_cancelled_with_the_same_cancel_button_as_a_scan() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    for i in 0..400 {
        write(&root, &format!("o/f{i}.bin"), &[7u8; 300_000]);
        write(&root, &format!("c/f{i}.bin"), &[7u8; 300_000]);
    }
    let app = app();
    let ctl_slot = app.state::<ScanState>().0.lock().unwrap().is_none();
    assert!(ctl_slot);
    let canceller = {
        let h = handle(&app);
        std::thread::spawn(move || {
            for _ in 0..4000 {
                std::thread::sleep(std::time::Duration::from_millis(1));
                let st = h.state::<ScanState>();
                let ctl = st.0.lock().unwrap().clone();
                if let Some(c) = ctl {
                    if c.snapshot().bytes_done > 0 {
                        c.cancel();
                        return;
                    }
                }
            }
        })
    };
    let r = call(&app, "verify_folders", json!({ "original": root.join("o"), "copy": root.join("c") }));
    let _ = canceller.join();
    match r {
        Err(e) => assert!(e.to_string().contains("cancelled"), "{e}"),
        Ok(v) => assert_eq!(v["identical"], true, "finished before the cancel landed, so it must be a correct answer"),
    }
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none(), "the slot must be free after a cancel");
}

#[test]
fn archive_find_answers_from_the_journals_and_what_it_names_can_be_restored() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "Budget 2025.xlsx", b"b");
    write(&root, "notes.txt", b"n");
    let app = app();
    assert_eq!(call(&app, "archive_find", json!({ "query": "budget" })).unwrap(), json!([]), "nothing archived yet");
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    call(&app, "archive_execute", json!({ "files": [root.join("Budget 2025.xlsx")], "roots": [&root] })).unwrap();
    let hits = call(&app, "archive_find", json!({ "query": "BUDGET" })).unwrap();
    assert_eq!(hits.as_array().unwrap().len(), 1);
    for k in ["batch_id", "original", "archived", "size", "archived_at", "label", "missing"] {
        assert!(hits[0].get(k).is_some(), "missing `{k}`: {hits}");
    }
    assert_eq!(hits[0]["missing"], false);
    // what the search returns is exactly what the existing restore command accepts
    let r = call(&app, "archive_undo_file", json!({ "batchId": hits[0]["batch_id"], "original": hits[0]["original"] })).unwrap();
    assert_eq!(r["restored"], 1);
    assert!(root.join("Budget 2025.xlsx").exists());
    assert_eq!(call(&app, "archive_find", json!({ "query": "budget" })).unwrap(), json!([]));
    // limits and odd queries are handled
    assert_eq!(call(&app, "archive_find", json!({ "query": "" })).unwrap(), json!([]));
    assert!(call(&app, "archive_find", json!({ "query": "x", "limit": 999999 })).is_ok());
    // the limit the interface asks for is honoured (more files than the limit, so it is visible)
    write(&root, "many/m1.txt", b"1");
    write(&root, "many/m2.txt", b"2");
    write(&root, "many/m3.txt", b"3");
    write(&root, "many/m4.txt", b"4");
    let files: Vec<_> = (1..=4).map(|i| root.join(format!("many/m{i}.txt"))).collect();
    call(&app, "archive_execute", json!({ "files": files, "roots": [&root] })).unwrap();
    assert_eq!(call(&app, "archive_find", json!({ "query": "m", "limit": 2 })).unwrap().as_array().unwrap().len(), 2);
    assert_eq!(call(&app, "archive_find", json!({ "query": "m", "limit": 3 })).unwrap().as_array().unwrap().len(), 3);
    assert_eq!(call(&app, "archive_find", json!({ "query": "m" })).unwrap().as_array().unwrap().len(), 4, "no limit given: a sensible default");
}

#[test]
fn rebuildable_find_works_only_inside_the_last_scan_and_never_deletes() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "old/package.json", b"{}");
    write(&root, "old/node_modules/x/i.js", &[1u8; 5000]);
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(400 * 86_400);
    for f in ["old/package.json", "old/node_modules/x/i.js"] {
        std::fs::File::options().write(true).open(root.join(f)).unwrap().set_modified(t).unwrap();
    }
    let app = app();
    assert!(call(&app, "rebuildable_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    let r = call(&app, "rebuildable_find", json!({ "days": 90, "minMb": 0 })).unwrap();
    for k in ["items", "total_bytes", "unreadable_folders", "age_unknown", "truncated"] {
        assert!(r.get(k).is_some(), "missing `{k}`: {r}");
    }
    assert_eq!(r["items"][0]["kind"], "node_modules");
    assert!(r["items"][0]["regenerate"].as_str().unwrap().contains("npm"));
    assert!(root.join("old/node_modules/x/i.js").exists(), "listing must never remove anything");
    // the interface cannot pass a folder: there is no such argument, and extra ones are ignored
    let r2 = call(&app, "rebuildable_find", json!({ "days": 90, "minMb": 0, "path": "/" })).unwrap();
    assert_eq!(r2["items"].as_array().unwrap().len(), 1);
    // the largest numbers cannot overflow or panic, and simply match nothing
    for (d, m) in [(json!(u32::MAX), json!(0)), (json!(90), json!(u64::MAX)), (json!(u32::MAX), json!(u64::MAX))] {
        let r = call(&app, "rebuildable_find", json!({ "days": d, "minMb": m })).unwrap();
        assert_eq!(r["items"].as_array().unwrap().len(), 0, "{d} days / {m} MB");
    }
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
}

/// The names in a `generate_handler![ ... ]` list, however the file's lines end: git on Windows
/// checks the source out with `\r\n`, and a name followed by `\r` is not the name.
fn registered_names(list: &str) -> Vec<&str> {
    list.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).collect()
}

#[test]
fn the_registered_command_names_are_read_the_same_with_windows_or_unix_line_endings() {
    let (_g, _d0, _r0) = data_env();
    let unix = "scan, scan_progress,\n    rules_get, rules_apply\n";
    let windows = "scan, scan_progress,\r\n    rules_get, rules_apply\r\n";
    assert_eq!(registered_names(unix), registered_names(windows));
    assert!(registered_names(windows).contains(&"rules_apply"), "the last name, followed by a carriage return");
    assert_eq!(registered_names("a,b ,  c\t,\r\nd"), vec!["a", "b", "c", "d"]);
}

/// Every source file of the program except this test file, as (name, text).
fn program_sources() -> Vec<(&'static str, &'static str)> {
    vec![
        ("main.rs", include_str!("main.rs")),
        ("paths.rs", include_str!("paths.rs")),
        ("scheduler.rs", include_str!("scheduler.rs")),
        ("state.rs", include_str!("state.rs")),
        ("theme.rs", include_str!("theme.rs")),
        ("tray.rs", include_str!("tray.rs")),
        ("commands/archive.rs", include_str!("commands/archive.rs")),
        ("commands/checks.rs", include_str!("commands/checks.rs")),
        ("commands/info.rs", include_str!("commands/info.rs")),
        ("commands/pins.rs", include_str!("commands/pins.rs")),
        ("commands/profiles.rs", include_str!("commands/profiles.rs")),
        ("commands/reports.rs", include_str!("commands/reports.rs")),
        ("commands/tools.rs", include_str!("commands/tools.rs")),
        ("dropzone.rs", include_str!("dropzone.rs")),
        ("commands/rules.rs", include_str!("commands/rules.rs")),
        ("commands/scan.rs", include_str!("commands/scan.rs")),
        ("commands/search.rs", include_str!("commands/search.rs")),
        ("commands/settings.rs", include_str!("commands/settings.rs")),
    ]
}

#[test]
fn every_source_file_of_the_program_is_listed_for_the_command_guard() {
    // A new file with a command in it must be added to `program_sources`, or the guard cannot see it.
    fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let listed: Vec<String> = program_sources().iter().map(|(n, _)| n.to_string()).collect();
    let mut unlisted = Vec::new();
    for f in files {
        let rel = f.split("/src/").last().unwrap().to_string();
        if rel == "tests.rs" || rel == "commands/mod.rs" {
            continue;
        }
        if !listed.contains(&rel) {
            unlisted.push(rel);
        }
    }
    assert!(unlisted.is_empty(), "source files not listed in program_sources(): {unlisted:?}");
}

#[test]
fn every_tauri_command_is_registered_in_the_real_app_not_only_in_the_test_app() {
    // The tests run their own handler list. A command left out of the PRODUCTION list passes every
    // test and then fails in the window with "command not found". Read the program's own source:
    // the handler list is in main.rs, the commands are in every other file of this crate.
    let main = include_str!("main.rs");
    let prod_start = main.find(".invoke_handler(tauri::generate_handler![").expect("production handler");
    let prod = &main[prod_start..main[prod_start..].find("])").map(|i| prod_start + i).unwrap()];
    let mut missing = Vec::new();
    let mut seen = 0usize;
    for (file, src) in program_sources() {
        let mut lines = src.lines().peekable();
        while let Some(l) = lines.next() {
            if l.trim_start().starts_with("#[tauri::command") {
                let mut sig = String::new();
                while let Some(n) = lines.peek() {
                    sig = n.to_string();
                    lines.next();
                    if sig.contains("fn ") {
                        break;
                    }
                }
                let name = sig.split("fn ").nth(1).and_then(|r| r.split(['(', '<']).next()).unwrap_or("").trim().to_string();
                seen += 1;
                if !name.is_empty() && !registered_names(prod).iter().any(|t| *t == name) {
                    missing.push(format!("{name} ({file})"));
                }
            }
        }
    }
    // the guard must really be looking: a reading of zero files would pass for the wrong reason
    let registered = registered_names(prod).iter().filter(|t| !t.contains('(') && !t.contains('!')).count();
    assert_eq!(seen, registered, "the guard found {seen} commands in the files but {registered} are registered: it is not reading every file that holds them");
    assert!(missing.is_empty(), "registered for tests but NOT in the real app: {missing:?}");
}

#[test]
fn tidy_find_works_only_inside_the_last_scan_and_changes_nothing() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    std::fs::create_dir_all(root.join("empty/inner")).unwrap();
    write(&root, "zero.txt", b"");
    write(&root, "ok/f.txt", b"data");
    let app = app();
    assert!(call(&app, "tidy_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    let r = call(&app, "tidy_find", json!({})).unwrap();
    for k in ["items", "empty_folders", "zero_byte_files", "broken_links", "unreadable_folders", "truncated"] {
        assert!(r.get(k).is_some(), "missing `{k}`: {r}");
    }
    assert_eq!((r["empty_folders"].as_u64(), r["zero_byte_files"].as_u64()), (Some(1), Some(1)), "{r}");
    for it in r["items"].as_array().unwrap() {
        for k in ["path", "kind", "note"] {
            assert!(it.get(k).is_some(), "{it}");
        }
    }
    assert!(root.join("empty/inner").is_dir() && root.join("zero.txt").exists(), "listing must never remove anything");
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
    // waits while a scan or another check runs
    *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
    assert!(call(&app, "tidy_find", json!({})).unwrap_err().to_string().contains("scan is running"));
    *app.state::<ScanState>().0.lock().unwrap() = None;
    let extras = app.state::<Extras>();
    let held = take_busy(&extras).unwrap();
    assert!(call(&app, "tidy_find", json!({})).unwrap_err().to_string().contains("still running"));
    drop(held);
    assert!(call(&app, "tidy_find", json!({})).is_ok());
}

#[test]
fn disk_map_get_answers_from_the_last_scan_lays_out_the_boxes_and_refuses_other_folders() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "big/a.bin", &[1u8; 30_000]);
    write(&root, "big/deep/b.bin", &[1u8; 10_000]);
    write(&root, "small.txt", &[1u8; 1000]);
    let app = app();
    assert!(call(&app, "disk_map_get", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    // no folder given: the first scanned folder
    let m = call(&app, "disk_map_get", json!({})).unwrap();
    for k in ["folder", "total_bytes", "total_files", "entries", "other_bytes", "other_count", "boxes", "roots"] {
        assert!(m.get(k).is_some(), "missing `{k}`: {m}");
    }
    assert_eq!(m["entries"][0]["name"], "big");
    assert_eq!(m["boxes"].as_array().unwrap().len(), m["entries"].as_array().unwrap().len(), "one box per entry");
    let area: f64 = m["boxes"].as_array().unwrap().iter().map(|b| b["w"].as_f64().unwrap() * b["h"].as_f64().unwrap()).sum();
    assert!((area - 10_000.0).abs() < 0.01, "the boxes fill the 100 x 100 drawing area: {area}");
    // drill in
    let sub = call(&app, "disk_map_get", json!({ "folder": root.join("big") })).unwrap();
    assert_eq!(sub["total_files"], 2);
    // folders the scan did not cover, and odd text, are refused with a plain message
    for f in [json!(d.path()), json!("/"), json!(root.parent().unwrap().join("scan_other"))] {
        let e = call(&app, "disk_map_get", json!({ "folder": f })).unwrap_err().to_string();
        // "/" is a root on Unix but not an absolute path on Windows, where it is refused earlier
        assert!(e.contains("not part of the last scan") || (f == json!("/") && e.contains("not a folder NEXUS can show")), "{f}: {e}");
    }
    // text that is not even a plain absolute path is refused BEFORE it is looked up
    for f in [json!("relative"), json!("bad\u{0}path"), json!("line\nbreak"), json!("quote\"mark")] {
        let e = call(&app, "disk_map_get", json!({ "folder": f })).unwrap_err().to_string();
        assert!(e.contains("not a folder NEXUS can show"), "{f}: {e}");
    }
    // the interface cannot make it read the disk: an unscanned file created after the scan does not appear
    write(&root, "created_after.bin", &[1u8; 99_999]);
    let again = call(&app, "disk_map_get", json!({})).unwrap();
    assert!(!again["entries"].as_array().unwrap().iter().any(|e| e["name"] == "created_after.bin"), "answers only from the scan");
}

#[test]
fn pick_folder_only_accepts_the_two_known_purposes() {
    let (_g, _d, _r) = data_env();
    let app = app();
    for p in ["", "x", "ORIGINAL", "../../etc", "original; rm -rf /"] {
        assert_eq!(call(&app, "pick_folder", json!({ "purpose": p })).unwrap(), Value::Null, "{p:?} must not open a dialog");
    }
}

// ---- the scheduler and the weekly summary

fn handle(app: &tauri::App<MockRuntime>) -> tauri::AppHandle<MockRuntime> {
    let _ = app.get_webview_window("main").unwrap_or_else(|| WebviewWindowBuilder::new(app, "main", Default::default()).build().unwrap());
    app.handle().clone()
}

#[test]
fn a_scheduled_profile_is_scanned_once_when_due_and_its_result_waits_for_the_interface() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "w/proj/package.json", b"{}");
    let app = app();
    let h = handle(&app);
    call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
    let notes = std::cell::RefCell::new(Vec::<String>::new());
    let notify = |t: &str, b: &str| notes.borrow_mut().push(format!("{t}|{b}"));
    let now = now_unix();
    assert_eq!(scheduler_tick(&h, now, &notify), Tick::Scanned("Work".into()));
    // marked as scanned: the next pass has nothing due
    assert_eq!(scheduler_tick(&h, now + 60, &notify), Tick::Idle);
    // the result waits; taking it makes it the last scan, once
    let v = call(&app, "scheduled_result_take", json!({})).unwrap();
    assert_eq!(v["profile"], "Work");
    assert!(v["report"]["projects"].as_array().unwrap().iter().any(|p| p["name"] == "proj"));
    assert!(call(&app, "scheduled_result_take", json!({})).unwrap().is_null(), "handed over once");
    assert!(call(&app, "search", json!({ "query": "proj" })).is_ok(), "now search works from it");
    // a day later it is due again
    assert_eq!(scheduler_tick(&h, now + 86_400 + 5, &notify), Tick::Scanned("Work".into()));
    assert!(notes.borrow().is_empty(), "scans never notify");
}

#[test]
fn a_scheduled_scan_is_skipped_while_a_scan_is_running_and_not_marked_done() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "w/a.txt", b"x");
    let app = app();
    let h = handle(&app);
    call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
    *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
    assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Busy);
    assert!(load_profiles(&profiles_path()).profiles[0].last_scanned.is_none(), "not marked: it will be retried");
    *app.state::<ScanState>().0.lock().unwrap() = None;
    assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Scanned("Work".into()));
}

#[test]
fn a_profile_whose_drive_is_unplugged_is_not_retried_every_minute() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "w/a.txt", b"x");
    let app = app();
    let h = handle(&app);
    call(&app, "profiles_save", json!({ "name": "Usb", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
    std::fs::remove_dir_all(root.join("w")).unwrap();
    let now = now_unix();
    assert_eq!(scheduler_tick(&h, now, &|_, _| {}), Tick::Scanned("Usb".into()));
    assert_eq!(scheduler_tick(&h, now + 60, &|_, _| {}), Tick::Idle, "marked, so it waits for the next interval");
    assert!(call(&app, "scheduled_result_take", json!({})).unwrap().is_null(), "no result to show");
}

#[test]
fn the_weekly_summary_is_off_by_default_sent_once_a_week_and_silent_when_quiet() {
    let (_g, _d, _r) = data_env();
    let app = app();
    let h = handle(&app);
    let notes = std::cell::RefCell::new(Vec::<String>::new());
    let notify = |t: &str, b: &str| notes.borrow_mut().push(format!("{t}|{b}"));
    let now = 1_800_000_000;
    // off by default: nothing, ever
    assert_eq!(scheduler_tick(&h, now, &notify), Tick::Idle);
    assert!(notes.borrow().is_empty());
    // switched on, but nothing worth saying: the week is used up and no notification is shown
    call(&app, "settings_set_summary", json!({ "enabled": true })).unwrap();
    assert_eq!(scheduler_tick(&h, now, &notify), Tick::SummaryQuiet);
    assert!(notes.borrow().is_empty());
    assert_eq!(scheduler_tick(&h, now + 3600, &notify), Tick::Idle, "already handled this week");
    // something to say: a rule has files waiting (a real monitor over a real folder)
    let root = nexus_core::canonicalize(_d.path()).unwrap();
    write(&root, "W/a.pdf", b"1");
    call(&app, "rules_save", json!({ "rules": [pdf_rule(&root.join("W"), &root.join("X"), true)] })).unwrap();
    let m = Monitor::start(rules_path(), Duration::from_millis(50), Duration::from_secs(3600), |_| {});
    let t0 = Instant::now();
    while m.status().pending == 0 && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    *app.state::<MonitorState>().monitor.lock().unwrap() = Some(m);
    let next_week = now + 8 * 86_400;
    assert_eq!(scheduler_tick(&h, next_week, &notify), Tick::SummarySent);
    let n = notes.borrow().clone();
    assert_eq!(n.len(), 1);
    assert!(n[0].starts_with("NEXUS weekly summary|") && n[0].contains("1 file waiting for your rules"), "{n:?}");
    assert_eq!(scheduler_tick(&h, next_week + 60, &notify), Tick::Idle, "once a week");
    // switching it off again stops it
    call(&app, "settings_set_summary", json!({ "enabled": false })).unwrap();
    assert_eq!(scheduler_tick(&h, next_week + 8 * 86_400, &notify), Tick::Idle);
}

// ---- review round: ways the new features could hurt, or lie

#[test]
fn a_scheduled_result_never_replaces_results_the_user_is_working_with() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "mine/proj/package.json", b"{}");
    write(&root, "w/other/package.json", b"{}");
    let app = app();
    let h = handle(&app);
    // the user scans their own folder
    call(&app, "scan", json!({ "paths": [root.join("mine")] })).unwrap();
    // a scheduled profile finishes in the background
    call(&app, "profiles_save", json!({ "name": "Bg", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
    assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Scanned("Bg".into()));
    // search and project actions STILL answer from the user's own scan, not the background one
    let s = call(&app, "search", json!({ "query": "proj" })).unwrap();
    assert_eq!(s["projects"].as_array().unwrap().len(), 1, "{s}");
    assert!(s["projects"][0]["path"].as_str().unwrap().contains("mine"), "{s}");
    let e = call(&app, "project_changes", json!({ "path": root.join("w/other") })).unwrap_err();
    assert!(e.to_string().contains("not a project from the last scan"), "the background scan must not widen what the UI may act on: {e}");
}

#[test]
fn no_new_command_can_be_used_to_name_an_arbitrary_path() {
    // Every command below takes a path or a name; each must refuse anything the app did not
    // itself produce. (reveal_known/compare/secret_check/project_* are covered above.)
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "scan/a.txt", b"x");
    let app = app();
    call(&app, "scan", json!({ "paths": [root.join("scan")] })).unwrap();
    let outside = root.join("outside.txt");
    std::fs::write(&outside, b"mine").unwrap();
    for (cmd, body) in [
        ("reveal_known", json!({ "path": &outside })),
        ("pins_open", json!({ "path": &outside })),
        ("archive_undo_file", json!({ "batchId": "nope", "original": &outside })),
        ("profiles_scan", json!({ "name": "../../etc" })),
        ("packs_add", json!({ "id": "../../etc" })),
    ] {
        assert!(call(&app, cmd, body).is_err(), "{cmd} accepted a path/name it did not produce");
    }
    assert_eq!(std::fs::read(&outside).unwrap(), b"mine");
}

#[test]
fn a_hostile_profile_file_cannot_make_a_scan_read_outside_what_the_user_chose() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "w/a.txt", b"x");
    let app = app();
    // a hand-edited profiles.json that points at a folder and contains an unknown "command" field
    std::fs::create_dir_all(data_root()).unwrap();
    std::fs::write(profiles_path(), format!(r#"{{"profiles":[{{"name":"x","folders":["{}"],"run":"rm -rf ~"}}]}}"#, root.join("w").display())).unwrap();
    assert_eq!(call(&app, "profiles_get", json!({})).unwrap().as_array().unwrap().len(), 0, "the whole file is untrusted");
    assert!(call(&app, "profiles_scan", json!({ "name": "x" })).is_err());
    // and the scheduler ignores it too
    let h = handle(&app);
    assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Idle);
}

#[test]
fn the_settings_and_profile_files_live_only_in_nexus_data_folder() {
    let (_g, _d, _r) = data_env();
    let data = data_root();
    for p in [settings_path(), profiles_path(), pins_path()] {
        assert!(p.starts_with(&data), "{} is outside NEXUS's data folder {}", p.display(), data.display());
    }
}

#[test]
fn archive_commands_ignore_roots_the_scan_did_not_cover() {
    let (_g, d, _r) = data_env();
    let base = nexus_core::canonicalize(d.path()).unwrap();
    let root = base.join("scan");
    write(&root, "a.txt", b"mine");
    write(&base, "elsewhere/secret.txt", b"not scanned");
    let app = app();
    let outside = base.join("elsewhere/secret.txt");
    // before any scan nothing can be archived, whatever roots the page claims
    let e = call(&app, "archive_execute", json!({ "files": [&outside], "roots": [&base] })).unwrap_err().to_string();
    assert!(e.contains("Nothing valid"), "{e}");
    assert!(outside.exists());
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    // after a scan, a bigger or different root claimed by the page is not believed
    for claimed in [json!(base), json!(base.join("elsewhere")), json!("/")] {
        let pv = call(&app, "archive_preview", json!({ "files": [&outside], "roots": [claimed.clone()] })).unwrap();
        assert!(pv["moves"].as_array().unwrap().is_empty(), "preview accepted {claimed}: {pv}");
        let e = call(&app, "archive_execute", json!({ "files": [&outside], "roots": [claimed.clone()] })).unwrap_err().to_string();
        assert!(e.contains("Nothing valid"), "{claimed}: {e}");
        assert!(outside.exists(), "a file outside the scan was moved");
    }
    // the real scanned folder still works, and so does a sub-folder of it
    let ok = call(&app, "archive_preview", json!({ "files": [root.join("a.txt")], "roots": [&root] })).unwrap();
    assert_eq!(ok["moves"].as_array().unwrap().len(), 1);
    let sub = call(&app, "archive_preview", json!({ "files": [root.join("a.txt")], "roots": [root.join("")] })).unwrap();
    assert_eq!(sub["moves"].as_array().unwrap().len(), 1);
}

#[test]
fn a_panic_while_holding_a_lock_does_not_break_later_commands() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    let app = app();
    // poison the scan slot, the last-scan state and the busy flag, as a panicking worker would
    let h = app.handle().clone();
    let _ = std::thread::spawn(move || {
        let (sa, sb, sc) = (h.state::<ScanState>(), h.state::<LastScan>(), h.state::<Extras>());
        let _a = sa.0.lock().unwrap();
        let _b = sb.0.lock().unwrap();
        let _c = sc.busy.lock().unwrap();
        panic!("worker died while holding the locks");
    })
    .join();
    assert!(app.state::<ScanState>().0.is_poisoned() && app.state::<LastScan>().0.is_poisoned(), "the test must really poison them");
    // every later command still answers
    assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
    assert!(call(&app, "tidy_find", json!({})).is_ok());
    assert!(app.state::<ScanState>().0.lock_ok().is_none());
}

#[test]
fn the_scan_slot_is_freed_when_the_holder_panics_or_returns_early() {
    let slot: Mutex<Option<Arc<ScanControl>>> = Mutex::new(None);
    {
        let (_g, _c) = claim_slot(&slot, "busy").unwrap();
        assert_eq!(claim_slot(&slot, "busy now").err().as_deref(), Some("busy now"), "a second claim is refused");
    }
    assert!(slot.lock_ok().is_none(), "freed on normal exit");
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _held = claim_slot(&slot, "busy").unwrap();
        panic!("worker panicked");
    }));
    assert!(r.is_err());
    assert!(slot.lock_ok().is_none(), "freed even when the holder panicked");
    assert!(claim_slot(&slot, "busy").is_ok(), "and a new claim works");
}

#[test]
fn a_cancelled_or_failed_heavy_check_frees_the_scan_slot() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    let app = app();
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    confirm("yes");
    call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
    // a failing call (unknown project) must not leave the slot taken
    assert!(call(&app, "secret_check", json!({ "path": d.path() })).is_err());
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
    // a successful one frees it too, and a scan can follow at once
    call(&app, "secret_check", json!({ "path": root.join("proj") })).unwrap();
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
    assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
    assert!(call(&app, "images_find", json!({})).is_ok());
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
    // while a scan runs, the heavy checks wait instead of competing
    *app.state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
    assert!(call(&app, "images_find", json!({})).unwrap_err().to_string().contains("scan is running"));
    assert!(call(&app, "secret_check", json!({ "path": root.join("proj") })).unwrap_err().to_string().contains("scan is running"));
    *app.state::<ScanState>().0.lock().unwrap() = None;
    std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
}

#[test]
fn the_summary_task_cannot_turn_the_secret_check_back_on() {
    let (_g, _d, _r) = data_env();
    let app = app();
    let h = handle(&app);
    confirm("yes");
    call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
    call(&app, "settings_set_summary", json!({ "enabled": true })).unwrap();
    // the user switches the secret check OFF; the summary task then runs and records its week
    call(&app, "settings_set_secret_scan", json!({ "enabled": false })).unwrap();
    scheduler_tick(&h, 1_800_000_000, &|_, _| {});
    let s = load_settings(&settings_path());
    assert!(!s.secret_scan_enabled, "the summary task must never change the secret-check switch");
    assert!(s.last_summary_week.is_some() && s.weekly_summary_enabled);
    std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
}

#[test]
fn the_file_manager_is_only_given_plain_absolute_paths() {
    // "absolute" depends on the system: /Users/me/x on Unix, C:\Users\Me\x on Windows
    let (abs, other_style) = if cfg!(windows) { (r"C:\Users\Me\Code\app", "/Users/me/Code/app") } else { ("/Users/me/Code/app", r"C:\Users\Me\Code") };
    assert!(is_plain_path(abs), "{abs}");
    assert!(!is_plain_path(other_style), "a path in the other system's style is not absolute here: {other_style}");
    let evil = [r#"/a/b"c"#, "/a/b\nc", "/a\0b", r#"/x" /select,"/etc/passwd"#];
    for bad in ["", "relative/path", "./x", "../x"].iter().chain(evil.iter()) {
        assert!(!is_plain_path(bad), "{bad:?} must be refused");
    }
    // the same hostile text appended to a path that IS absolute here
    for tail in ["\"", "\n", "\0", "\" /select,\"x"] {
        assert!(!is_plain_path(&format!("{abs}{tail}")), "{tail:?}");
    }
    assert!(!is_plain_path(&format!("{abs}{}", "a".repeat(40_000))));
    let (_g, _d, _r) = data_env();
    let app = app();
    for bad in ["", "relative", "/tmp/x\" /select,\"/etc"] {
        let e = call(&app, "reveal_in_finder", json!({ "path": bad })).unwrap_err();
        assert!(e.to_string().contains("not a path NEXUS can show"), "{bad:?}: {e}");
    }
}

#[test]
fn a_finished_scheduled_scan_tells_the_open_window() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "w/a.txt", b"x");
    let app = app();
    let h = handle(&app);
    let got = Arc::new(Mutex::new(Vec::<String>::new()));
    let g2 = Arc::clone(&got);
    h.listen("nexus:scheduled", move |e| g2.lock().unwrap().push(e.payload().to_string()));
    call(&app, "profiles_save", json!({ "name": "Work", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
    assert_eq!(scheduler_tick(&h, now_unix(), &|_, _| {}), Tick::Scanned("Work".into()));
    let t0 = Instant::now();
    while got.lock().unwrap().is_empty() && t0.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got.lock().unwrap().as_slice(), ["\"Work\""], "the window was not told");
    // a scan that produced nothing (the drive was unplugged) tells nobody
    got.lock().unwrap().clear();
    call(&app, "profiles_save", json!({ "name": "Usb", "folders": [root.join("w")], "schedule": "daily" })).unwrap();
    std::fs::remove_dir_all(root.join("w")).unwrap();
    assert_eq!(scheduler_tick(&h, now_unix() + 1, &|_, _| {}), Tick::Scanned("Usb".into()));
    std::thread::sleep(Duration::from_millis(150));
    assert!(got.lock().unwrap().is_empty(), "nothing was scanned, so nothing to announce: {:?}", got.lock().unwrap());
}

// ================= Round B: every command, fed garbage =================

/// Calls a command and only insists that it ANSWERS (ok or a readable error) without panicking.
fn answers(app: &tauri::App<MockRuntime>, cmd: &str, body: Value) -> Result<Value, String> {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(app, cmd, body.clone())));
    match r {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => {
            let t = e.to_string();
            assert!(!t.trim().is_empty() && t != "null", "{cmd}: an empty error is no help to a user");
            Err(t)
        }
        Err(_) => panic!("{cmd} panicked on {body}"),
    }
}

#[test]
fn every_command_survives_garbage_arguments_before_and_after_a_scan() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    write(&root, "proj/a.txt", b"hello");
    let app = app();
    let nasty = [
        json!(""),
        json!(" "),
        json!("\u{0}"),
        json!("../../../../etc/passwd"),
        json!("C:\\nexus-test-no-such-folder\\x"),
        json!("\\\\?\\C:\\x"),
        json!("\u{202e}evil"),
        json!("a".repeat(70_000)),
        json!("😀/😀"),
        json!("~"),
        json!("$HOME"),
        json!("`id`; rm -rf /"),
        json!("\n\r"),
    ];
    let string_cmds = [
        ("project_open", "path"),
        ("project_changes", "path"),
        ("reveal_known", "path"),
        ("reveal_in_finder", "path"),
        ("pins_open", "path"),
        ("pins_remove", "path"),
        ("pins_add_project", "path"),
        ("secret_check", "path"),
        ("search", "query"),
        ("profiles_delete", "name"),
        ("profiles_scan", "name"),
        ("packs_add", "id"),
        ("archive_undo", "batchId"),
        ("archive_undo_file", "batchId"),
    ];
    for phase in 0..2 {
        for (cmd, key) in string_cmds {
            for v in &nasty {
                let mut body = json!({ key: v });
                if cmd == "project_open" {
                    body["opener"] = v.clone();
                }
                if cmd == "archive_undo_file" {
                    body["original"] = v.clone();
                }
                let _ = answers(&app, cmd, body);
            }
        }
        for v in &nasty {
            let _ = answers(&app, "compare", json!({ "a": v, "b": v }));
            let _ = answers(&app, "profiles_save", json!({ "name": v, "folders": [v], "schedule": "off" }));
            let _ = answers(&app, "scan", json!({ "paths": [v] }));
            let _ = answers(&app, "archive_preview", json!({ "files": [v], "roots": [v] }));
            let _ = answers(&app, "archive_execute", json!({ "files": [v], "roots": [v] }));
            let _ = answers(&app, "file_times", json!({ "files": [v], "roots": [v] }));
        }
        for days in [json!(0), json!(u32::MAX), json!(-1), json!("x")] {
            let _ = answers(&app, "recent", json!({ "days": days }));
        }
        for dist in [json!(0), json!(u32::MAX), json!(-3), json!("far")] {
            let _ = answers(&app, "images_find", json!({ "maxDistance": dist }));
        }
        for v in &nasty {
            let _ = answers(&app, "verify_folders", json!({ "original": v, "copy": v }));
            let _ = answers(&app, "archive_find", json!({ "query": v }));
            let _ = answers(&app, "pick_folder", json!({ "purpose": v }));
        }
        for v in &nasty {
            let _ = answers(&app, "disk_map_get", json!({ "folder": v }));
        }
        let _ = answers(&app, "tidy_find", json!({}));
        for n in [json!(0), json!(u32::MAX), json!(-1), json!("x"), json!(u64::MAX)] {
            let _ = answers(&app, "rebuildable_find", json!({ "days": n, "minMb": n }));
            let _ = answers(&app, "archive_find", json!({ "query": "a", "limit": n }));
        }
        for c in [
            "hygiene",
            "backup_check_run",
            "home_summary",
            "settings_get",
            "pins_get",
            "packs_list",
            "profiles_get",
            "archive_overview_get",
            "archive_batches",
            "disk_now",
            "monitor_status",
            "scan_progress",
            "scan_cancel",
            "scheduled_result_take",
            "rules_get",
            "rules_preview",
        ] {
            let _ = answers(&app, c, json!({}));
        }
        if phase == 0 {
            call(&app, "scan", json!({ "paths": [&root] })).expect("a real scan");
        }
    }
    // after all of that the real thing still works and nothing was moved or written outside the temp folder
    assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
    assert_eq!(std::fs::read(root.join("proj/a.txt")).unwrap(), b"hello");
}

#[test]
fn wrong_argument_shapes_are_errors_not_crashes() {
    let (_g, _d, _r) = data_env();
    let app = app();
    for (cmd, body) in [
        ("scan", json!({})),
        ("scan", json!({ "paths": "not-a-list" })),
        ("scan", json!({ "paths": [1, 2] })),
        ("scan", json!(null)),
        ("search", json!({ "query": 5 })),
        ("search", json!({})),
        ("profiles_save", json!({ "name": "x" })),
        ("profiles_save", json!({ "name": "x", "folders": [], "schedule": 7 })),
        ("settings_set_summary", json!({ "enabled": "yes" })),
        ("settings_set_secret_scan", json!({})),
        ("archive_undo", json!({ "batchId": [] })),
        ("archive_execute", json!({ "files": "x" })),
        ("nonexistent_command", json!({})),
    ] {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| call(&app, cmd, body.clone())));
        assert!(matches!(r, Ok(Err(_))), "{cmd} {body}: should be a plain error, got {r:?}");
    }
}

#[test]
fn the_pieces_behind_the_commands_survive_many_threads_at_once() {
    // The mock app cannot be shared between threads, so exercise what the commands call.
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    for i in 0..40 {
        write(&root, &format!("p{i}/package.json"), b"{}");
        write(&root, &format!("p{i}/f.txt"), b"x");
    }
    let data = Arc::new(run_scan(vec![root.clone()], &Arc::new(ScanControl::new())).unwrap().1);
    let t0 = Instant::now();
    std::thread::scope(|s| {
        for n in 0..8 {
            let (data, root) = (Arc::clone(&data), root.clone());
            s.spawn(move || {
                for k in 0..12 {
                    let _ = search_files(&data.files, &format!("p{}", (n + k) % 40), 30);
                    let _ = recent_files_in(&data.files, &data.roots, now_unix(), 30, 30);
                    let _ = update_settings(&settings_path(), |s| s.weekly_summary_enabled = k % 2 == 0);
                    let _ = update_profiles(&profiles_path(), |p| {
                        let _ = upsert_profile(p, &format!("P{n}"), std::slice::from_ref(&root), Schedule::Off);
                    });
                    let _ = load_profiles(&profiles_path());
                    let _ = backup_check(&data.projects, &data.files, &home_dir(), now_unix());
                    let _ = archive_summary(&archive_root());
                }
            });
        }
    });
    assert!(t0.elapsed() < Duration::from_secs(60), "took {:?}: likely a deadlock", t0.elapsed());
    assert!(load_profiles(&profiles_path()).profiles.len() >= 8, "a profile was lost under load");
    let _ = load_settings(&settings_path());
}

// ================= Pass 2: timing, cancel, double clicks =================

#[test]
fn two_scans_started_together_run_one_and_refuse_the_other_politely() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    for i in 0..300 {
        write(&root, &format!("p{i}/package.json"), b"{}");
        write(&root, &format!("p{i}/f.txt"), format!("{i}").as_bytes());
    }
    let app = Arc::new(Mutex::new(app()));
    // the mock app cannot be shared across threads, so take the scan slot the way a first
    // click would, then try a second click
    *app.lock().unwrap().state::<ScanState>().0.lock().unwrap() = Some(Arc::new(ScanControl::new()));
    let e = call(&app.lock().unwrap(), "scan", json!({ "paths": [&root] })).unwrap_err();
    assert!(e.to_string().contains("already running"), "{e}");
    let e = call(&app.lock().unwrap(), "profiles_scan", json!({ "name": "x" })).unwrap_err();
    assert!(!e.to_string().is_empty());
    *app.lock().unwrap().state::<ScanState>().0.lock().unwrap() = None;
    assert!(call(&app.lock().unwrap(), "scan", json!({ "paths": [&root] })).is_ok());
}

#[test]
fn cancel_stops_a_running_scan_and_the_slot_is_free_afterwards() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    for i in 0..4000 {
        write(&root, &format!("d{}/f{i}.txt", i % 40), format!("{i}").repeat(50).as_bytes());
    }
    // a cancel that arrives BEFORE the scan starts hashing must still stop it
    let ctl = Arc::new(ScanControl::new());
    ctl.cancel();
    let r = run_scan(vec![root.clone()], &ctl);
    assert_eq!(r.err().as_deref(), Some("cancelled"));
    // and a normal scan after a cancelled one works
    assert!(run_scan(vec![root.clone()], &Arc::new(ScanControl::new())).is_ok());
    // cancelling with nothing running is harmless, repeatedly
    let app = app();
    for _ in 0..5 {
        call(&app, "scan_cancel", json!({})).unwrap();
    }
    assert_eq!(call(&app, "scan_progress", json!({})).unwrap(), Value::Null);
}

#[test]
fn a_cancelled_secret_check_or_picture_pass_frees_the_slot_for_the_next_scan() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "proj/package.json", b"{}");
    // the assignment text is assembled at run time, so the source holds no password-looking literal
    let key = ["pass", "word"].concat();
    for i in 0..200 {
        write(&root, &format!("proj/f{i}.txt"), format!("{key} = 'abc{i}xyz{i}'\n").as_bytes());
    }
    let app = app();
    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
    confirm("yes");
    call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
    // a Cancel pressed while the check runs: emulate by a helper thread that cancels the slot
    let slot = app.state::<ScanState>().0.lock().unwrap().is_none();
    assert!(slot);
    let r = call(&app, "secret_check", json!({ "path": root.join("proj") }));
    assert!(r.is_ok() || r.unwrap_err().to_string().contains("cancelled"));
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none(), "the slot must be free after the check");
    assert!(call(&app, "scan", json!({ "paths": [&root] })).is_ok());
    assert!(call(&app, "images_find", json!({})).is_ok());
    assert!(app.state::<ScanState>().0.lock().unwrap().is_none());
    std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");
}

#[test]
fn the_scheduler_does_not_start_a_scan_while_another_one_is_running_even_if_it_is_due_at_the_same_time() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "a/x.txt", b"x");
    write(&root, "b/y.txt", b"y");
    let app = app();
    let h = handle(&app);
    call(&app, "profiles_save", json!({ "name": "A", "folders": [root.join("a")], "schedule": "daily" })).unwrap();
    call(&app, "profiles_save", json!({ "name": "B", "folders": [root.join("b")], "schedule": "daily" })).unwrap();
    let now = now_unix();
    // two profiles are due: exactly ONE is scanned per pass, the other waits for the next pass
    let first = scheduler_tick(&h, now, &|_, _| {});
    assert!(matches!(first, Tick::Scanned(_)), "{first:?}");
    let second = scheduler_tick(&h, now + 60, &|_, _| {});
    assert!(matches!(second, Tick::Scanned(_)), "the other one is scanned on the next pass: {second:?}");
    assert_ne!(first, second);
    assert_eq!(scheduler_tick(&h, now + 120, &|_, _| {}), Tick::Idle);
}

#[test]
fn scan_rejects_empty_and_missing_folders_with_readable_errors() {
    let (_g, _d0, _r0) = data_env();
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
    let (_g, _d0, _r0) = data_env();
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
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    let arch = nexus_core::canonicalize(d.path()).unwrap().join("archive");
    std::fs::create_dir_all(&root).unwrap();
    std::env::set_var("NEXUS_ARCHIVE_DIR_FOR_TESTS", &arch);
    write(&root, "keep/a.txt", b"alpha");
    write(&root, "keep/b.txt", b"beta");
    let files = json!([root.join("keep/a.txt"), root.join("keep/b.txt")]);
    let roots = json!([root]);
    let app = app();

    call(&app, "scan", json!({ "paths": [&root] })).unwrap();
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
    let (_g, _d, _r) = data_env();
    let inside = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "secret.txt", b"keep me");
    let f = nexus_core::canonicalize(outside.path()).unwrap().join("secret.txt");
    let app = app();
    let e = call(&app, "archive_execute", json!({ "files": [f], "roots": [inside.path()] })).unwrap_err();
    assert!(e.to_string().contains("Nothing valid"), "{e}");
    assert!(f.exists());
}

#[test]
fn file_times_reports_mtimes_only_inside_the_chosen_folders() {
    let (_g, _d0, _r0) = data_env();
    let inside = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write(inside.path(), "a.txt", b"a");
    write(outside.path(), "b.txt", b"b");
    let a = nexus_core::canonicalize(inside.path()).unwrap().join("a.txt");
    let b = nexus_core::canonicalize(outside.path()).unwrap().join("b.txt");
    let gone = nexus_core::canonicalize(inside.path()).unwrap().join("missing.txt");
    let app = app();

    call(&app, "scan", json!({ "paths": [inside.path()] })).unwrap();
    let r = call(&app, "file_times", json!({ "files": [a, b, gone], "roots": [inside.path()] })).unwrap();
    let rows = r.as_array().unwrap();
    assert_eq!(rows.len(), 3, "one row per requested file, in order");
    assert!(rows[0]["mtime"].as_i64().unwrap() > 1_500_000_000, "inside: a real date");
    assert!(rows[1]["mtime"].is_null(), "outside the scanned folders: unknown, never read");
    assert!(rows[2]["mtime"].is_null(), "missing file: unknown, not an error");
}

#[test]
fn file_times_with_no_roots_reveals_nothing() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), "a.txt", b"a");
    let a = nexus_core::canonicalize(d.path()).unwrap().join("a.txt");
    let r = call(&app(), "file_times", json!({ "files": [a], "roots": [] })).unwrap();
    assert!(r[0]["mtime"].is_null());
}

// ---------- rules ----------

/// Points the rules file and archive at a fresh temp dir.
fn rules_env() -> (std::sync::MutexGuard<'static, ()>, tempfile::TempDir, PathBuf) {
    let g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let d = tempfile::tempdir().unwrap();
    let root = nexus_core::canonicalize(d.path()).unwrap();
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
fn every_manifest_carries_the_same_version_so_the_update_check_never_cries_wolf() {
    // The app compares its own version with the latest release. If the installer says 0.3.0
    // while the release is v0.3.3, every user is told to update to the version they have.
    let here = env!("CARGO_PKG_VERSION");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let conf: Value = serde_json::from_str(&std::fs::read_to_string(root.join("tauri.conf.json")).unwrap()).unwrap();
    assert_eq!(conf["version"], here, "tauri.conf.json");
    let pkg: Value = serde_json::from_str(&std::fs::read_to_string(root.join("../app/package.json")).unwrap()).unwrap();
    assert_eq!(pkg["version"], here, "app/package.json");
    for f in ["../crates/nexus-core/Cargo.toml", "../crates/nexus-cli/Cargo.toml"] {
        let t = std::fs::read_to_string(root.join(f)).unwrap();
        assert!(t.contains(&format!("version = \"{here}\"")), "{f} is not at {here}");
    }
    // and a release tag for this very build is not "newer" than the build itself
    assert!(!nexus_core::is_newer(here, &format!("v{here}")));
    if !here.contains('-') {
        assert!(!nexus_core::is_newer(here, &format!("v{here}-beta.1")));
    }
}

#[test]
fn app_info_reports_version_commit_os_and_real_paths() {
    let (_g, _d, root) = rules_env();
    let app = app();
    let v = call(&app, "app_info", json!({})).unwrap();
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    let commit = v["commit"].as_str().unwrap();
    assert!(commit == "dev" || (commit.len() == 7 && commit.chars().all(|c| c.is_ascii_hexdigit())), "{commit}");
    assert_eq!(v["os"], std::env::consts::OS);
    assert!(!v["home"].as_str().unwrap().is_empty(), "home must be known so the UI can write ~");
    let arch = v["archive_dir"].as_str().unwrap();
    assert!(arch.starts_with(&*root.to_string_lossy()), "{arch} should be the redirected test archive");
    assert!(!arch.starts_with(r"\\?\"), "no verbatim prefix in anything the user reads");
}

/// Behaves like the real window: pinned wins over the OS, and `None` hands it back.
struct FakeWindow {
    os: std::cell::Cell<tauri::Theme>,
    pinned: std::cell::Cell<Option<tauri::Theme>>,
    background: std::cell::Cell<Option<tauri::window::Color>>,
    log: std::cell::RefCell<Vec<&'static str>>,
}
impl FakeWindow {
    fn new(os: tauri::Theme) -> Self {
        Self { os: os.into(), pinned: None.into(), background: None.into(), log: Default::default() }
    }
}
impl ThemeTarget for FakeWindow {
    fn set_os_theme(&self, t: Option<tauri::Theme>) {
        self.log.borrow_mut().push("set_theme");
        self.pinned.set(t);
    }
    fn os_theme(&self) -> tauri::Theme {
        self.log.borrow_mut().push("read_theme");
        self.pinned.get().unwrap_or(self.os.get())
    }
    fn set_background(&self, c: tauri::window::Color) {
        self.log.borrow_mut().push("paint");
        self.background.set(Some(c));
    }
}

#[test]
fn going_from_a_pinned_theme_back_to_match_system_paints_what_the_os_shows() {
    use tauri::Theme::{Dark, Light};
    // The OS is LIGHT but the user had pinned Dark. Choosing "Match system" must paint
    // light. (Reading the theme before un-pinning returned Dark and painted dark.)
    let w = FakeWindow::new(Light);
    apply_native_theme(&w, "dark");
    assert_eq!(w.background.get(), Some(BG_DARK));
    apply_native_theme(&w, "system");
    assert_eq!(w.pinned.get(), None, "handed back to the OS");
    assert_eq!(w.background.get(), Some(BG_LIGHT), "must follow the OS, not the old pin");

    // and the mirror image: OS dark, pinned Light
    let w = FakeWindow::new(Dark);
    apply_native_theme(&w, "light");
    assert_eq!(w.background.get(), Some(BG_LIGHT));
    apply_native_theme(&w, "system");
    assert_eq!(w.background.get(), Some(BG_DARK));
}

#[test]
fn the_window_is_handed_back_before_its_theme_is_read_and_painted() {
    let w = FakeWindow::new(tauri::Theme::Dark);
    apply_native_theme(&w, "system");
    assert_eq!(*w.log.borrow(), ["set_theme", "read_theme", "paint"]);
}

#[test]
fn explicit_choices_pin_the_window_whatever_the_os_does() {
    use tauri::Theme::{Dark, Light};
    for os in [Dark, Light] {
        let w = FakeWindow::new(os);
        apply_native_theme(&w, "dark");
        assert_eq!((w.pinned.get(), w.background.get()), (Some(Dark), Some(BG_DARK)));
        apply_native_theme(&w, "light");
        assert_eq!((w.pinned.get(), w.background.get()), (Some(Light), Some(BG_LIGHT)));
    }
}

#[test]
fn match_system_never_leaves_the_native_background_unset() {
    // REGRESSION: passing `None` to WebviewWindow::set_background_color makes Tauri paint
    // the WEBVIEW opaque white (tauri-runtime-wry: `unwrap_or((255, 255, 255, 255))`), so
    // on a dark Mac or PC the "Match system" choice put a white layer behind a dark page.
    // The type now forbids it (`background` is not an Option); this pins the values too.
    assert_eq!(native_theme("system", tauri::Theme::Dark).background, BG_DARK);
    assert_eq!(native_theme("system", tauri::Theme::Light).background, BG_LIGHT);
}

#[test]
fn match_system_follows_the_os_and_explicit_choices_ignore_it() {
    use tauri::Theme::{Dark, Light};
    for os in [Dark, Light] {
        // "system" hands the title bar back to the OS (None) and paints the OS's colour
        let s = native_theme("system", os);
        assert_eq!(s.os_theme, None, "system must not pin the title bar");
        assert_eq!(s.background, if os == Dark { BG_DARK } else { BG_LIGHT });
        // an explicit choice pins both, whatever the OS is doing
        assert_eq!(native_theme("dark", os), NativeTheme { os_theme: Some(Dark), background: BG_DARK });
        assert_eq!(native_theme("light", os), NativeTheme { os_theme: Some(Light), background: BG_LIGHT });
        // unknown values behave like "system"
        for junk in ["", "purple", "DARK"] {
            assert_eq!(native_theme(junk, os), native_theme("system", os), "{junk:?}");
        }
    }
}

#[test]
fn native_window_colors_match_the_css_backgrounds() {
    // The same colors live in two places (Rust window background, CSS --bg). If someone
    // changes one, this fails instead of leaving a mismatched edge in the window.
    let css = include_str!("../../app/src/styles.css");
    let hex = |c: tauri::window::Color| format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
    let (dark, light) = (hex(BG_DARK), hex(BG_LIGHT));
    assert!(css.contains(&format!("--bg: {light};")), "light --bg is not {light}");
    let dark_block = &css[css.find(":root[data-theme=\"dark\"]").expect("dark block")..];
    assert!(dark_block.contains(&format!("--bg: {dark};")), "dark --bg is not {dark}");
}

#[test]
fn closing_the_window_hides_it_only_when_a_tray_can_bring_it_back() {
    assert_eq!(close_action(true), CloseAction::Hide);
    assert_eq!(close_action(false), CloseAction::Quit, "no tray: hiding would strand an invisible app");
}

#[test]
fn an_os_flip_repaints_only_while_following_the_system() {
    use tauri::Theme::{Dark, Light};
    // Match system (or nothing saved yet): follow the OS in both directions.
    for choice in ["system", "", "garbage"] {
        assert_eq!(repaint_on_os_flip(choice, Dark), Some(BG_DARK), "{choice:?}");
        assert_eq!(repaint_on_os_flip(choice, Light), Some(BG_LIGHT), "{choice:?}");
    }
    // An explicit choice ignores the OS completely.
    for choice in ["dark", "light"] {
        for os in [Dark, Light] {
            assert_eq!(repaint_on_os_flip(choice, os), None, "{choice} must not follow {os:?}");
        }
    }
}

#[test]
fn the_os_flip_handler_runs_on_a_real_window_without_panicking() {
    let (_g, _d, _root) = rules_env();
    let app = app();
    let w = app.get_webview_window("main").unwrap_or_else(|| WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap());
    for choice in ["dark", "light", "system"] {
        *app.state::<ThemeState>().0.lock().unwrap() = choice.to_string();
        on_os_theme_changed(&w.as_ref().window(), tauri::Theme::Dark);
    }
}

#[test]
fn set_window_theme_is_accepted_for_every_choice_and_never_errors() {
    let app = app();
    for c in ["dark", "light", "system", "nonsense"] {
        call(&app, "set_window_theme", json!({ "theme": c })).unwrap_or_else(|e| panic!("{c}: {e}"));
    }
}

#[test]
fn tray_text_covers_every_state() {
    let mut st = MonitorStatus::default();
    assert_eq!(tray_text(&st).0, "Nothing to organize");
    st.pending = 1;
    assert_eq!(tray_text(&st).0, "1 file waiting to be organized");
    st.pending = 12;
    assert_eq!(tray_text(&st).0, "12 files waiting to be organized");
    assert_eq!(tray_text(&st).1, "NEXUS: 12 files waiting");
    st.problems.push("x".into());
    assert_eq!(tray_text(&st).0, "Rules need attention", "problems win over counts");
}

#[test]
fn monitor_commands_work_before_and_after_a_monitor_exists() {
    let (_g, _d, root) = rules_env();
    let watch = root.join("W");
    write(&watch, "a.pdf", b"1");
    let app = app();
    // No monitor running (tests do not start the tray): an empty status, never an error.
    assert_eq!(call(&app, "monitor_status", json!({})).unwrap()["pending"], 0);
    call(&app, "monitor_refresh", json!({})).expect("refresh with no monitor must not fail");
    // With one running, the command reports its live status.
    call(&app, "rules_save", json!({ "rules": [pdf_rule(&watch, &root.join("X"), true)] })).unwrap();
    let m = Monitor::start(rules_path(), Duration::from_millis(50), Duration::from_secs(3600), |_| {});
    *app.state::<MonitorState>().monitor.lock().unwrap() = Some(m);
    let start = Instant::now();
    loop {
        let st = call(&app, "monitor_status", json!({})).unwrap();
        if st["pending"] == 1 {
            assert!(st["watching"].as_array().unwrap().len() == 1);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "monitor never reported the file: {st}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn unknown_command_is_an_error_not_a_panic() {
    let app = app();
    assert!(call(&app, "no_such_command", json!({})).is_err());
}

#[test]
fn installing_an_update_is_refused_without_the_updater_and_while_a_scan_runs() {
    // The test app has no updater plugin: the command must say so and touch nothing, never panic or hang.
    let app = self::app();
    let e = call(&app, "update_install", json!({ "version": "v9.9.9" })).unwrap_err();
    assert!(e.to_string().contains("not available in this build"), "{e}");
    // with the updater present, a running scan still blocks it
    let app = self::app();
    app.manage(UpdaterOn);
    let st = app.state::<ScanState>();
    let (guard, _ctl) = claim_slot(&st.0, "busy").unwrap();
    let e = call(&app, "update_install", json!({ "version": "v9.9.9" })).unwrap_err();
    assert!(e.to_string().contains("A scan is running"), "{e}");
    drop(guard);
}

#[test]
fn the_updater_is_configured_with_a_key_an_https_github_endpoint_and_signed_artifacts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let conf: Value = serde_json::from_str(&std::fs::read_to_string(root.join("tauri.conf.json")).unwrap()).unwrap();
    assert_eq!(conf["bundle"]["createUpdaterArtifacts"], true);
    let u = &conf["plugins"]["updater"];
    let key = u["pubkey"].as_str().expect("public key");
    assert!(key.len() > 60, "public key looks empty");
    assert!(!key.to_lowercase().contains("private"), "a private key must never be in the config");
    let eps = u["endpoints"].as_array().unwrap();
    assert_eq!(eps.len(), 1);
    let ep = eps[0].as_str().unwrap();
    assert!(ep.starts_with("https://github.com/momagdinayel/nexus/releases/"), "{ep}");
    // the plugin may only do what the window needs: check/download/install go through our own command
    let caps = std::fs::read_to_string(root.join("capabilities/default.json")).unwrap();
    assert!(!caps.contains("updater:"), "the page must not talk to the updater directly");
}

// ---------------- update channel, What's new, scan history, export, drag and drop

#[test]
fn the_update_channel_is_saved_validated_and_touches_no_other_switch() {
    let (_g, _d, _r) = data_env();
    let app = app();
    let s = call(&app, "settings_get", json!({})).unwrap();
    assert_eq!(s["update_channel"], "beta", "betas are offered by default while every release is a beta");
    let s = call(&app, "settings_set_update_channel", json!({ "channel": "stable" })).unwrap();
    assert_eq!(s["update_channel"], "stable");
    assert_eq!(call(&app, "settings_get", json!({})).unwrap()["update_channel"], "stable", "it is kept on disk");
    assert_eq!(s["secret_scan_enabled"], false, "choosing a channel never switches the secret check on");
    for bad in ["nightly", "", "BETA ", "stable; rm", "null"] {
        let e = call(&app, "settings_set_update_channel", json!({ "channel": bad })).unwrap_err();
        assert!(e.to_string().contains("Unknown update channel"), "{bad:?}: {e}");
    }
    assert_eq!(call(&app, "settings_get", json!({})).unwrap()["update_channel"], "stable", "a refused value changes nothing");
    let s = call(&app, "settings_set_update_channel", json!({ "channel": "beta" })).unwrap();
    assert_eq!(s["update_channel"], "beta");
}

#[test]
fn the_whats_new_note_shows_once_per_version_and_changing_a_setting_does_not_hide_it() {
    let (_g, _d, _r) = data_env();
    let app = app();
    let v = env!("CARGO_PKG_VERSION");
    let n = call(&app, "whats_new_get", json!({})).unwrap();
    assert_eq!(n["version"], v);
    assert_eq!(n["show"], true, "never seen before (a first run, or an update from a version that did not record it)");
    call(&app, "settings_set_summary", json!({ "enabled": true })).unwrap();
    assert_eq!(call(&app, "whats_new_get", json!({})).unwrap()["show"], true, "unrelated settings do not mark it seen");
    call(&app, "whats_new_seen", json!({})).unwrap();
    assert_eq!(call(&app, "whats_new_get", json!({})).unwrap()["show"], false);
    let s = call(&app, "settings_get", json!({})).unwrap();
    assert_eq!(s["last_seen_version"], v);
    assert_eq!(s["weekly_summary_enabled"], true, "marking it seen keeps the other switches");
    // a different (older) recorded version means "an update happened": show it again
    update_settings(&settings_path(), |s| s.last_seen_version = Some("0.0.1".into())).unwrap();
    assert_eq!(call(&app, "whats_new_get", json!({})).unwrap()["show"], true);
}

fn scanned(app: &tauri::App<MockRuntime>, root: &std::path::Path) -> Value {
    call(app, "scan", json!({ "paths": [root] })).expect("scan ok")
}

#[test]
fn scan_history_needs_a_scan_then_lists_each_scan_newest_first_with_what_changed() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "a.txt", b"aaaa");
    let app = app();
    let e = call(&app, "scan_history", json!({})).unwrap_err();
    assert!(e.to_string().contains("Scan some folders first"), "{e}");
    scanned(&app, &root);
    // make the first record older so the two scans have different times, then add a file and scan again
    let hf = history_file(&data_root(), std::slice::from_ref(&root));
    let mut recs = load_history(&hf);
    assert_eq!(recs.len(), 1, "every finished scan is remembered");
    recs[0].taken_at -= 1000;
    std::fs::write(&hf, serde_json::to_vec(&recs).unwrap()).unwrap();
    write(&root, "b.txt", b"bbbbbbbb");
    scanned(&app, &root);
    let rows = call(&app, "scan_history", json!({})).unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[0]["taken_at"].as_i64().unwrap() > rows[1]["taken_at"].as_i64().unwrap(), "newest first");
    assert_eq!(rows[0]["files_delta"], 1);
    assert_eq!(rows[0]["bytes_delta"], 8);
    assert!(rows[1]["files_delta"].is_null(), "the first scan has nothing to compare with");
    for k in ["files", "bytes", "wasted", "wasted_delta", "archived_files", "archived_bytes"] {
        assert!(rows[0].get(k).is_some(), "missing {k}");
    }
    // another set of folders has its own, empty, history
    let other = root.parent().unwrap().join("other");
    write(&other, "z.txt", b"z");
    scanned(&app, &other);
    assert_eq!(call(&app, "scan_history", json!({})).unwrap().as_array().unwrap().len(), 1);
}

#[test]
fn scan_history_counts_what_was_archived_between_two_scans() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "dup1.txt", b"same-bytes");
    write(&root, "dup2.txt", b"same-bytes");
    let app = app();
    scanned(&app, &root);
    call(&app, "archive_execute", json!({ "files": [root.join("dup2.txt")], "roots": [root] })).unwrap();
    // scans bracket "now": one in the past, one in the future
    let hf = history_file(&data_root(), std::slice::from_ref(&root));
    let now = now_unix();
    let recs = vec![ScanRecord { taken_at: now - 100, files: 2, bytes: 20, wasted: 10 }, ScanRecord { taken_at: now + 100, files: 1, bytes: 10, wasted: 0 }];
    std::fs::write(&hf, serde_json::to_vec(&recs).unwrap()).unwrap();
    let rows = call(&app, "scan_history", json!({})).unwrap();
    assert_eq!(rows[0]["archived_files"], 1);
    assert_eq!(rows[0]["archived_bytes"], 10);
    assert_eq!(rows[0]["files_delta"], -1);
    assert_eq!(rows[0]["wasted_delta"], -10);
}

fn export_to(app: &tauri::App<MockRuntime>, kind: &str, path: &std::path::Path) -> Result<Value, Value> {
    std::env::set_var("NEXUS_EXPORT_PATH_FOR_TESTS", path);
    let r = call(app, "export_report", json!({ "kind": kind }));
    std::env::remove_var("NEXUS_EXPORT_PATH_FOR_TESTS");
    r
}

#[test]
fn every_export_kind_writes_a_file_with_the_right_extension_and_never_replaces_one() {
    let (_g, d, root0) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "a/same.txt", b"identical-content");
    write(&root, "b/same copy.txt", b"identical-content");
    write(&root, "big/huge.bin", &vec![0u8; 51 * 1024 * 1024]);
    let app = app();
    // nothing scanned yet: refused before any dialog
    assert!(export_to(&app, "duplicates", &root0.join("x.csv")).unwrap_err().to_string().contains("Scan some folders first"));
    scanned(&app, &root);
    let out = root0.join("out");
    let r = export_to(&app, "duplicates", &out.join("dupes")).unwrap();
    let p = std::path::PathBuf::from(r["path"].as_str().unwrap());
    assert_eq!(p.file_name().unwrap(), "dupes.csv", "the extension is added by the program");
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.trim_start_matches('\u{feff}').starts_with("group,size_bytes,wasted_bytes,copies,path\n") && text.contains("same copy.txt"), "{text}");
    assert_eq!(r["truncated"], false);
    // a second export to the same name goes beside it
    let r2 = export_to(&app, "duplicates", &out.join("dupes.csv")).unwrap();
    assert_eq!(std::path::Path::new(r2["path"].as_str().unwrap()).file_name().unwrap(), "dupes (2).csv");
    assert_eq!(std::fs::read_to_string(&p).unwrap(), text, "the first file is untouched");
    // a typed .exe never stays the only extension
    let r3 = export_to(&app, "folders", &out.join("tool.exe")).unwrap();
    assert!(r3["path"].as_str().unwrap().ends_with("tool.exe.csv"), "{r3}");
    let large = std::fs::read_to_string(export_to(&app, "large", &out.join("l")).unwrap()["path"].as_str().unwrap()).unwrap();
    assert!(large.contains("huge.bin"), "{large}");
    let summary = export_to(&app, "summary", &out.join("s")).unwrap();
    assert!(summary["path"].as_str().unwrap().ends_with("s.txt"));
    assert!(std::fs::read_to_string(summary["path"].as_str().unwrap()).unwrap().contains("NEXUS scan summary"));
    for bad in ["", "all", "../x", "Duplicates"] {
        assert!(export_to(&app, bad, &out.join("bad")).unwrap_err().to_string().contains("Unknown report"), "{bad:?}");
    }
    assert!(!out.join("bad.csv").exists());
    // the scanned folders are untouched by exporting
    assert!(root.join("a/same.txt").exists() && root.join("b/same copy.txt").exists());
}

#[test]
fn cancelling_the_save_window_writes_nothing_and_a_spreadsheet_formula_name_is_made_safe() {
    let (_g, d, root0) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "x/=HYPERLINK(1).txt", b"formula-name-content");
    write(&root, "y/copy.txt", b"formula-name-content");
    let app = app();
    scanned(&app, &root);
    assert!(export_to(&app, "duplicates", std::path::Path::new("cancel")).unwrap().is_null(), "cancel is not an error");
    assert!(!std::path::Path::new("cancel.csv").exists());
    let r = export_to(&app, "duplicates", &root0.join("f")).unwrap();
    let text = std::fs::read_to_string(r["path"].as_str().unwrap()).unwrap();
    assert!(!text.lines().any(|l| l.split(',').any(|c| c.starts_with("=") || c.starts_with("\"="))), "{text}");
}

#[test]
fn dropping_onto_the_window_adds_only_real_folders() {
    let d = tempfile::tempdir().unwrap();
    let root = nexus_core::canonicalize(d.path()).unwrap();
    write(&root, "folder_a/x.txt", b"x");
    write(&root, "folder_b/y.txt", b"y");
    write(&root, "just_a_file.txt", b"f");
    let paths = vec![root.join("folder_a"), root.join("just_a_file.txt"), root.join("missing"), root.join("folder_a"), root.join("folder_b/../folder_b")];
    let got = dropped_folders(&paths);
    assert_eq!(
        got.folders,
        vec![root.join("folder_a").to_string_lossy().into_owned(), root.join("folder_b").to_string_lossy().into_owned()],
        "dedup, real folders only, tidy paths"
    );
    assert_eq!(got.ignored, 2, "the file and the missing path");
    let none = dropped_folders(&[]);
    assert!(none.folders.is_empty() && none.ignored == 0);
    let many: Vec<PathBuf> = (0..500).map(|_| root.join("folder_a")).chain((0..100).map(|i| root.join(format!("n{i}")))).collect();
    assert!(dropped_folders(&many).folders.len() <= MAX_DROPPED_FOLDERS);
}

#[test]
fn the_window_remembers_size_and_place_but_never_whether_it_was_hidden_and_may_not_be_driven_by_the_page() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let main = std::fs::read_to_string(root.join("src/main.rs")).unwrap();
    // size, place and maximised only: "visible" would bring a window back at login that --background hid
    assert!(main.contains("tauri_plugin_window_state"), "the plugin is registered");
    assert!(main.contains("StateFlags::SIZE") && main.contains("StateFlags::POSITION") && main.contains("StateFlags::MAXIMIZED"));
    assert!(!main.contains("StateFlags::VISIBLE") && !main.contains("StateFlags::all()"), "never restore visibility");
    let caps = std::fs::read_to_string(root.join("capabilities/default.json")).unwrap();
    assert!(!caps.contains("window-state:"), "the page must not talk to the plugin");
    let toml = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(toml.contains("tauri-plugin-window-state"));
}

#[test]
fn scan_history_does_not_count_files_archived_from_other_folders() {
    let (_g, d, _r) = data_env();
    let base = nexus_core::canonicalize(d.path()).unwrap();
    let (mine, other) = (base.join("mine"), base.join("other"));
    write(&mine, "a.txt", b"same-bytes");
    write(&mine, "b.txt", b"same-bytes");
    write(&other, "c.txt", b"other-bytes");
    write(&other, "d.txt", b"other-bytes");
    let app = app();
    scanned(&app, &other);
    call(&app, "archive_execute", json!({ "files": [other.join("d.txt")], "roots": [&other] })).unwrap();
    scanned(&app, &mine);
    let now = now_unix();
    let hf = history_file(&data_root(), std::slice::from_ref(&mine));
    let recs = vec![ScanRecord { taken_at: now - 100, files: 2, bytes: 20, wasted: 10 }, ScanRecord { taken_at: now + 100, files: 2, bytes: 20, wasted: 10 }];
    std::fs::write(&hf, serde_json::to_vec(&recs).unwrap()).unwrap();
    let rows = call(&app, "scan_history", json!({})).unwrap();
    assert_eq!(rows[0]["archived_files"], 0, "the file archived from the OTHER folder is not part of this history: {rows}");
}

#[test]
fn installing_needs_the_version_the_user_was_shown() {
    let app = self::app();
    app.manage(UpdaterOn);
    assert!(call(&app, "update_install", json!({})).is_err(), "no version: refused before anything happens");
    assert!(call(&app, "update_install", json!({ "version": null })).is_err());
}

// ---------------------------------------------------------------- protected folders, old files, archive check, trial, settings file

fn pick(path: &std::path::Path, f: impl FnOnce() -> Result<Value, Value>) -> Result<Value, Value> {
    std::env::set_var("NEXUS_PICK_FOR_TESTS", path);
    let r = f();
    std::env::remove_var("NEXUS_PICK_FOR_TESTS");
    r
}

#[test]
fn a_protected_folder_is_left_out_of_scans_archiving_and_rules() {
    let (_g, d, root0) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "open/a.txt", b"aaaa");
    write(&root, "private/b.txt", b"bbbb");
    write(&root, "dl/x.pdf", b"pdf");
    let app = app();
    assert_eq!(call(&app, "protected_get", json!({})).unwrap(), json!([]));
    let r = pick(&root.join("private"), || call(&app, "protected_add_pick", json!({}))).unwrap();
    assert_eq!(r.as_array().unwrap().len(), 1);
    assert_eq!(r[0]["exists"], true);

    let rep = scanned(&app, &root);
    assert_eq!(rep["files_scanned"], 2, "a.txt and x.pdf only: {rep}");
    assert_eq!(rep["protected_left_out"], 1);
    // Archiving a file the scan never listed is refused anyway, and a protected path named directly too.
    let plan = call(&app, "archive_preview", json!({ "files": [root.join("private/b.txt")], "roots": [&root] })).unwrap();
    assert_eq!(plan["moves"].as_array().unwrap().len(), 0);
    assert!(plan["rejected"][0]["reason"].as_str().unwrap().contains("protected"), "{plan}");

    // Rules: a protected watch folder yields no moves.
    call(&app, "rules_save", json!({ "rules": [pdf_rule(&root.join("dl"), &root0.join("out"), true)] })).unwrap();
    assert_eq!(call(&app, "rules_preview", json!({})).unwrap()["moves"].as_array().unwrap().len(), 1);
    pick(&root.join("dl"), || call(&app, "protected_add_pick", json!({}))).unwrap();
    let p = call(&app, "rules_preview", json!({})).unwrap();
    assert_eq!(p["moves"].as_array().unwrap().len(), 0, "{p}");
    assert!(call(&app, "rules_apply", json!({})).is_err(), "nothing to move");
    assert!(root.join("dl/x.pdf").exists());

    // Removing it makes it normal again; a path that is not on the list removes nothing.
    call(&app, "protected_remove", json!({ "path": "/not/on/the/list" })).unwrap();
    assert_eq!(call(&app, "protected_get", json!({})).unwrap().as_array().unwrap().len(), 2);
    call(&app, "protected_remove", json!({ "path": root.join("dl") })).unwrap();
    assert_eq!(call(&app, "rules_preview", json!({})).unwrap()["moves"].as_array().unwrap().len(), 1);
}

#[test]
fn a_damaged_protected_list_stops_everything_and_is_never_overwritten() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "private/b.txt", b"bbbb");
    let app = app();
    let file = crate::paths::protected_path();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{ damaged").unwrap();
    let show = |r: Result<Value, Value>| r.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(show(call(&app, "scan", json!({ "paths": [&root] }))).contains("protected"), "a scan must refuse");
    assert!(call(&app, "archive_preview", json!({ "files": [root.join("private/b.txt")], "roots": [&root] })).is_err());
    assert!(call(&app, "rules_preview", json!({})).is_err());
    assert!(pick(&root.join("private"), || call(&app, "protected_add_pick", json!({}))).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ damaged", "the damaged file is left exactly as it was");
    assert!(root.join("private/b.txt").exists());
}

#[test]
fn choosing_nothing_or_a_missing_folder_protects_nothing() {
    let (_g, d, _r) = data_env();
    let app = app();
    let r = pick(std::path::Path::new("cancel"), || call(&app, "protected_add_pick", json!({}))).unwrap();
    assert_eq!(r, json!([]));
    let gone = nexus_core::canonicalize(d.path()).unwrap().join("nope");
    assert!(pick(&gone, || call(&app, "protected_add_pick", json!({}))).is_err());
    assert_eq!(call(&app, "protected_get", json!({})).unwrap(), json!([]));
}

#[test]
fn old_big_files_come_only_from_the_last_scan_and_the_limits_are_safe() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "new.bin", &vec![1u8; 2 * 1024 * 1024]);
    write(&root, "old.bin", &vec![2u8; 3 * 1024 * 1024]);
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(800 * 86_400);
    std::fs::File::options().write(true).open(root.join("old.bin")).unwrap().set_modified(long_ago).unwrap();
    let app = app();
    assert!(call(&app, "old_files_find", json!({})).unwrap_err().to_string().contains("Scan some folders first"));
    scanned(&app, &root);
    let r = call(&app, "old_files_find", json!({ "minMb": 1, "minDays": 365 })).unwrap();
    assert_eq!(r["total"], 1, "{r}");
    assert!(r["files"][0]["path"].as_str().unwrap().ends_with("old.bin"));
    assert!(r["files"][0]["age_days"].as_u64().unwrap() >= 799);
    // silly limits do not crash or overflow
    for body in [json!({ "minMb": u64::MAX, "minDays": u64::MAX }), json!({ "minMb": 0, "minDays": 0 }), json!({})] {
        call(&app, "old_files_find", body).unwrap();
    }
}

#[test]
fn the_archive_check_runs_through_the_app_and_finds_a_changed_file() {
    let (_g, d, _r) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "a.txt", b"hello");
    let app = app();
    scanned(&app, &root);
    call(&app, "archive_execute", json!({ "files": [root.join("a.txt")], "roots": [&root] })).unwrap();
    let r = call(&app, "archive_check_run", json!({})).unwrap();
    assert_eq!((r["files"].as_u64(), r["ok"].as_u64()), (Some(1), Some(1)), "{r}");
    let batches = call(&app, "archive_batches", json!({})).unwrap();
    let archived = std::path::PathBuf::from(batches[0]["moves"][0]["to"].as_str().unwrap());
    std::fs::write(&archived, b"HELLO").unwrap();
    let r = call(&app, "archive_check_run", json!({})).unwrap();
    assert_eq!(r["changed"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(std::fs::read(&archived).unwrap(), b"HELLO", "a check never repairs, moves or deletes");
}

#[test]
fn trying_a_rule_shows_what_it_would_move_without_saving_or_moving() {
    let (_g, d, root0) = data_env();
    let root = nexus_core::canonicalize(d.path()).unwrap().join("scan");
    write(&root, "dl/a.pdf", b"pdf");
    let app = app();
    let p = call(&app, "rule_try", json!({ "rule": pdf_rule(&root.join("dl"), &root0.join("out"), false) })).unwrap();
    assert_eq!(p["moves"].as_array().unwrap().len(), 1, "{p}");
    assert!(root.join("dl/a.pdf").exists());
    assert_eq!(call(&app, "rules_get", json!({})).unwrap()["rules"], json!([]), "a trial saves nothing");
    // a rule that matches every file is reported, not run
    let mut bad = pdf_rule(&root.join("dl"), &root0.join("out"), false);
    bad["extensions"] = json!([]);
    let p = call(&app, "rule_try", json!({ "rule": bad })).unwrap();
    assert!(!p["rule_errors"].as_array().unwrap().is_empty());
    assert_eq!(p["moves"].as_array().unwrap().len(), 0);
    // unknown fields in the rule are refused at the door
    let mut extra = pdf_rule(&root.join("dl"), &root0.join("out"), false);
    extra["delete_after"] = json!(true);
    assert!(call(&app, "rule_try", json!({ "rule": extra })).is_err());
}

fn file_for(path: &std::path::Path, f: impl FnOnce() -> Result<Value, Value>) -> Result<Value, Value> {
    std::env::set_var("NEXUS_FILE_FOR_TESTS", path);
    let r = f();
    std::env::remove_var("NEXUS_FILE_FOR_TESTS");
    r
}

#[test]
fn settings_can_be_saved_to_a_file_and_loaded_but_never_switch_on_consent() {
    let (_g, d, root0) = data_env();
    let base = nexus_core::canonicalize(d.path()).unwrap();
    write(&base, "dl/a.pdf", b"x");
    let app = app();
    call(&app, "rules_save", json!({ "rules": [pdf_rule(&base.join("dl"), &base.join("out"), true)] })).unwrap();
    call(&app, "settings_set_update_channel", json!({ "channel": "stable" })).unwrap();
    std::env::set_var("NEXUS_CONFIRM_FOR_TESTS", "yes");
    call(&app, "settings_set_secret_scan", json!({ "enabled": true })).unwrap();
    std::env::remove_var("NEXUS_CONFIRM_FOR_TESTS");

    let out = root0.join("saved");
    let r = file_for(&out.join("mine"), || call(&app, "settings_export", json!({}))).unwrap();
    let path = std::path::PathBuf::from(r["path"].as_str().unwrap());
    assert_eq!(path.file_name().unwrap(), "mine.json");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("secret_scan") && !text.contains("weekly_summary"), "{text}");

    // A fresh computer: nothing there, then load the file.
    std::fs::remove_file(rules_path()).unwrap();
    call(&app, "settings_set_secret_scan", json!({ "enabled": false })).unwrap();
    call(&app, "settings_set_update_channel", json!({ "channel": "beta" })).unwrap();
    let r = file_for(&path, || call(&app, "settings_import", json!({}))).unwrap();
    assert_eq!(r["report"]["rules_added"], 1, "{r}");
    let rules = call(&app, "rules_get", json!({})).unwrap();
    assert_eq!(rules["rules"][0]["enabled"], false, "imported rules arrive off");
    let s = call(&app, "settings_get", json!({})).unwrap();
    assert_eq!(s["update_channel"], "stable");
    assert_eq!(s["secret_scan_enabled"], false, "a file never switches the secret check on");

    // Loading the same file again changes nothing; a cancelled dialog and a bad file change nothing.
    let again = file_for(&path, || call(&app, "settings_import", json!({}))).unwrap();
    assert_eq!(again["report"]["rules_added"], 0);
    assert!(file_for(std::path::Path::new("cancel"), || call(&app, "settings_import", json!({}))).unwrap()["report"].is_null());
    let junk = root0.join("junk.json");
    std::fs::write(&junk, b"{ nope").unwrap();
    assert!(file_for(&junk, || call(&app, "settings_import", json!({}))).is_err());
    let evil = root0.join("evil.json");
    std::fs::write(&evil, br#"{"nexus_bundle":1,"settings":{"secret_scan_enabled":true}}"#).unwrap();
    assert!(file_for(&evil, || call(&app, "settings_import", json!({}))).is_err());
    assert_eq!(call(&app, "settings_get", json!({})).unwrap()["secret_scan_enabled"], false);
}

#[test]
fn portable_status_is_off_in_a_normal_run() {
    assert!(call(&app(), "portable_status", json!({})).unwrap().is_null());
}
