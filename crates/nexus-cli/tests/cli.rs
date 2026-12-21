//! The command line, run as a real program (the way people and scripts use it).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn nexus() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nexus"))
}

struct Env {
    _d: tempfile::TempDir,
    root: PathBuf,
    data: PathBuf,
}

fn env() -> Env {
    let d = tempfile::tempdir().unwrap();
    let root = nexus_canon(d.path());
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir_all(root.join("scan")).unwrap();
    Env { _d: d, root, data }
}

fn nexus_canon(p: &Path) -> PathBuf {
    fs::canonicalize(p).unwrap()
}

fn w(root: &Path, rel: &str, data: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

fn run(e: &Env, args: &[&str]) -> Output {
    nexus()
        .args(["--data-dir", e.data.to_str().unwrap(), "--cache", e.data.join("cache.db").to_str().unwrap()])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}
fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}
fn scan_dir(e: &Env) -> String {
    e.root.join("scan").to_string_lossy().into_owned()
}

#[test]
fn search_finds_files_and_projects_in_text_and_json() {
    let e = env();
    w(&e.root, "scan/proj/package.json", b"{}");
    w(&e.root, "scan/proj/report_final.txt", b"x");
    w(&e.root, "scan/other/notes.txt", b"x");
    let o = run(&e, &["search", "report", &scan_dir(&e)]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("[file]") && out(&o).contains("report_final.txt") && !out(&o).contains("notes.txt"));
    let o = run(&e, &["--json", "search", "proj", &scan_dir(&e)]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("valid JSON");
    assert_eq!(v["projects"][0]["name"], "proj");
    assert!(v["files"].is_array());
    let o = run(&e, &["search", "zzzz-nothing", &scan_dir(&e)]);
    assert!(out(&o).contains("Nothing matches"));
}

#[test]
fn every_scanning_command_refuses_to_run_without_a_folder() {
    let e = env();
    for cmd in ["search x", "recent", "hygiene", "backup", "images"] {
        let args: Vec<&str> = cmd.split(' ').collect();
        let o = run(&e, &args);
        assert_eq!(o.status.code(), Some(2), "{cmd}: {}", err(&o));
        assert!(err(&o).contains("at least one folder"), "{cmd}: {}", err(&o));
    }
    let o = run(&e, &["recent", "/definitely/not/here"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("not a readable directory"));
}

#[test]
fn recent_lists_new_files_and_leaves_out_old_ones_hidden_ones_and_build_output() {
    let e = env();
    w(&e.root, "scan/new.txt", b"x");
    w(&e.root, "scan/node_modules/pkg/index.js", b"x");
    w(&e.root, "scan/.hidden", b"x");
    let old = e.root.join("scan/old.txt");
    fs::write(&old, b"x").unwrap();
    let f = fs::OpenOptions::new().write(true).open(&old).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400)).unwrap();
    let o = run(&e, &["recent", &scan_dir(&e), "--days", "7"]);
    let t = out(&o);
    assert!(t.contains("new.txt") && !t.contains("old.txt") && !t.contains("node_modules") && !t.contains(".hidden"), "{t}");
    let o = run(&e, &["--json", "recent", &scan_dir(&e), "--days", "365"]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2, "{v}");
    // silly values are clamped, never an error
    assert!(run(&e, &["recent", &scan_dir(&e), "--days", "0"]).status.success());
    assert!(run(&e, &["recent", &scan_dir(&e), "--days", "4000000000"]).status.success());
}

#[test]
fn hygiene_and_backup_report_each_project_and_say_what_they_cannot_see() {
    let e = env();
    w(&e.root, "scan/plain/package.json", b"{}");
    let o = run(&e, &["hygiene", &scan_dir(&e)]);
    assert!(o.status.success() && out(&o).contains("No Git projects"), "{}", out(&o));
    let o = run(&e, &["backup", &scan_dir(&e)]);
    let t = out(&o);
    assert!(t.contains("AT RISK") && t.contains("plain"), "{t}");
    assert!(t.contains("cannot see Time Machine"), "it must say what it cannot know: {t}");
    assert!(!t.to_lowercase().contains("not backed up"));
    let v: serde_json::Value = serde_json::from_str(&out(&run(&e, &["--json", "backup", &scan_dir(&e)]))).unwrap();
    assert_eq!(v[0]["risk"], "at_risk");
    let v: serde_json::Value = serde_json::from_str(&out(&run(&e, &["--json", "hygiene", &scan_dir(&e)]))).unwrap();
    assert!(v["items"].is_array() && v["unusual"].is_array());
}

#[test]
fn leaks_refuses_until_allowed_and_switching_on_needs_a_person_at_a_terminal() {
    let e = env();
    let key = ["AKIA", "ABCDEFGH", "IJKLMNOP"].concat();
    w(&e.root, "scan/proj/package.json", b"{}");
    w(&e.root, "scan/proj/config.txt", format!("aws = {key}\n").as_bytes());
    let proj = e.root.join("scan/proj");
    // off by default
    let o = run(&e, &["leaks", proj.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("switched off"), "{}", err(&o));
    assert!(!out(&o).contains("config.txt"), "it must not have read anything");
    // a script (no terminal) cannot switch it on, even by piping "yes"
    let mut c = nexus();
    c.args(["--data-dir", e.data.to_str().unwrap(), "settings", "secret-scan", "on"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().unwrap();
    {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(b"yes\n").unwrap();
    }
    let o = child.wait_with_output().unwrap();
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    assert!(err(&o).contains("only be switched on by answering a question at a terminal"), "{}", err(&o));
    assert!(out(&run(&e, &["--json", "settings", "show"])).contains("\"secret_scan_enabled\": false"));
    // even if the settings file is edited by hand to "on", the check works (that IS the user's choice)
    fs::write(e.data.join("settings.json"), br#"{"secret_scan_enabled": true}"#).unwrap();
    let o = run(&e, &["leaks", proj.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(3), "exit code 3 = found something: {} {}", out(&o), err(&o));
    let t = out(&o);
    assert!(t.contains("config.txt:1") && t.contains("AWS access key"), "{t}");
    assert!(!t.contains(&key) && !t.contains("IJKLMNOP") && !err(&o).contains("IJKLMNOP"), "the key value leaked: {t}");
    let j = out(&run(&e, &["--json", "leaks", proj.to_str().unwrap()]));
    assert!(!j.contains("IJKLMNOP") && j.contains("AWS access key"), "{j}");
    // a clean project exits 0
    w(&e.root, "scan/clean/a.txt", b"nothing here");
    let o = run(&e, &["leaks", e.root.join("scan/clean").to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", out(&o));
    // switching OFF needs no question and works in a script
    let o = run(&e, &["settings", "secret-scan", "off"]);
    assert!(o.status.success());
    assert_eq!(run(&e, &["leaks", proj.to_str().unwrap()]).status.code(), Some(2));
    // a value that is not on/off is refused by the parser
    assert!(!run(&e, &["settings", "secret-scan", "maybe"]).status.success());
}

#[test]
fn images_groups_lookalikes_and_never_moves_anything() {
    let e = env();
    // two identical pictures and one different
    let mk = image_bytes;
    w(&e.root, "scan/a.png", &mk(1));
    w(&e.root, "scan/b.png", &mk(1));
    w(&e.root, "scan/c.png", &mk(9));
    let before: Vec<_> = fs::read_dir(e.root.join("scan")).unwrap().flatten().map(|x| x.file_name()).collect();
    let o = run(&e, &["images", &scan_dir(&e)]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("look identical") && out(&o).contains("candidates"), "{}", out(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&run(&e, &["--json", "images", &scan_dir(&e), "--distance", "0"]))).unwrap();
    assert_eq!(v["groups"].as_array().unwrap().len(), 1, "{v}");
    let after: Vec<_> = fs::read_dir(e.root.join("scan")).unwrap().flatten().map(|x| x.file_name()).collect();
    assert_eq!(before.len(), after.len(), "nothing moved or removed");
    // a crazy distance is clamped, not an error
    assert!(run(&e, &["images", &scan_dir(&e), "--distance", "99999"]).status.success());
}

/// A small deterministic picture with structure, as PNG bytes (no image library needed here).
fn image_bytes(seed: u32) -> Vec<u8> {
    // uncompressed PNG: 64x64 grey, built by hand so the CLI tests need no extra dependency
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn adler(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &x in data {
            a = (a + u32::from(x)) % 65521;
            b = (b + a) % 65521;
        }
        (b << 16) | a
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    let (w, h) = (64u32, 64u32);
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0u8);
        for x in 0..w {
            let v = ((x * (seed + 2) * 5 + y * (seed * 3 + 1) * 3 + (x * y) / (seed + 1)) % 256) as u8;
            raw.push(v);
        }
    }
    let mut z = vec![0x78, 0x01];
    for (i, block) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        z.push(u8::from(last));
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler(&raw).to_be_bytes());
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

#[test]
fn undo_file_restores_one_file_and_refuses_others() {
    let e = env();
    let archive = e.root.join("arch");
    w(&e.root, "scan/a.txt", b"A");
    w(&e.root, "scan/b.txt", b"B");
    let o = run(
        &e,
        &[
            "archive",
            "--root",
            &scan_dir(&e),
            "--to",
            archive.to_str().unwrap(),
            "--yes",
            e.root.join("scan/a.txt").to_str().unwrap(),
            e.root.join("scan/b.txt").to_str().unwrap(),
        ],
    );
    assert!(o.status.success(), "{} {}", out(&o), err(&o));
    let id = out(&o).lines().find_map(|l| l.strip_prefix("Moved 2 files. Batch id: ")).expect("batch id").trim().to_string();
    let o = run(&e, &["undo-file", archive.to_str().unwrap(), &id, e.root.join("scan/a.txt").to_str().unwrap()]);
    assert!(o.status.success(), "{} {}", out(&o), err(&o));
    assert!(e.root.join("scan/a.txt").exists() && !e.root.join("scan/b.txt").exists());
    let o = run(&e, &["undo-file", archive.to_str().unwrap(), &id, "/etc/hosts"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("not in that batch"), "{}", err(&o));
    // b.txt is restored too; then archive c.txt, put a NEW c.txt in its place, and try to restore:
    // the new file must survive, the archived copy must stay, and the exit code must say it failed
    let o = run(&e, &["undo-file", archive.to_str().unwrap(), &id, e.root.join("scan/b.txt").to_str().unwrap()]);
    assert!(o.status.success());
    w(&e.root, "scan/c.txt", b"OLD");
    let o = run(&e, &["archive", "--root", &scan_dir(&e), "--to", archive.to_str().unwrap(), "--yes", e.root.join("scan/c.txt").to_str().unwrap()]);
    let id2 = out(&o).lines().find_map(|l| l.strip_prefix("Moved 1 files. Batch id: ")).expect("batch id").trim().to_string();
    w(&e.root, "scan/c.txt", b"NEW WORK");
    let o = run(&e, &["undo-file", archive.to_str().unwrap(), &id2, e.root.join("scan/c.txt").to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{} {}", out(&o), err(&o));
    assert!(out(&o).contains("NOT RESTORED") && out(&o).contains("already exists"), "{}", out(&o));
    assert_eq!(fs::read(e.root.join("scan/c.txt")).unwrap(), b"NEW WORK", "never overwritten");
}

#[test]
fn help_lists_the_new_commands_and_a_bad_command_fails_cleanly() {
    let e = env();
    let h = out(&run(&e, &["--help"]));
    for c in ["search", "recent", "hygiene", "backup", "images", "leaks", "settings", "undo-file"] {
        assert!(h.contains(c), "`{c}` missing from --help:\n{h}");
    }
    let o = run(&e, &["no-such-command"]);
    assert!(!o.status.success() && err(&o).contains("error"));
}

/// Run the program on a real (pseudo) terminal and type `answer` at its question. `expect` is on
/// every Mac and on the CI Linux machine; where it is missing the test is skipped, not failed.
fn ask_on_a_terminal(e: &Env, args: &[&str], answer: &str) -> Option<(i32, String)> {
    if Command::new("expect").arg("-v").output().is_err() {
        return None;
    }
    let script = format!(
        "set timeout 15\nspawn {} --data-dir {} {}\nexpect \"confirm:\"\nsend \"{}\\r\"\nexpect eof\ncatch wait r\nputs \"EXIT=[lindex $r 3]\"\n",
        env!("CARGO_BIN_EXE_nexus"),
        e.data.display(),
        args.join(" "),
        answer
    );
    let o = Command::new("expect").arg("-c").arg(script).output().ok()?;
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    let code = t.lines().find_map(|l| l.trim().strip_prefix("EXIT=")).and_then(|c| c.trim().parse().ok())?;
    Some((code, t))
}

#[test]
fn on_a_real_terminal_only_the_word_yes_switches_the_secret_check_on() {
    let e = env();
    let on = |e: &Env| {
        run(e, &["--json", "settings", "show"]).stdout.is_empty() || out(&run(e, &["--json", "settings", "show"])).contains("\"secret_scan_enabled\": true")
    };
    for wrong in ["no", "y", "YES!", "yes please", "", "ok", "true"] {
        let Some((code, t)) = ask_on_a_terminal(&e, &["settings", "secret-scan", "on"], wrong) else { return };
        assert_eq!(code, 1, "answer {wrong:?} must not confirm: {t}");
        assert!(!on(&e), "answer {wrong:?} switched it on");
    }
    let (code, _) = ask_on_a_terminal(&e, &["settings", "secret-scan", "on"], "yes").unwrap();
    assert_eq!(code, 0);
    assert!(on(&e));
}

#[test]
fn recent_clamps_the_number_of_days_instead_of_trusting_it() {
    let e = env();
    w(&e.root, "scan/new.txt", b"x");
    let old = e.root.join("scan/ancient.txt");
    fs::write(&old, b"x").unwrap();
    let f = fs::OpenOptions::new().write(true).open(&old).unwrap();
    // 2 years old: inside an unclamped "4,000,000,000 days", outside the clamped 365
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 365 * 86_400)).unwrap();
    let t = out(&run(&e, &["recent", &scan_dir(&e), "--days", "4000000000"]));
    assert!(t.contains("new.txt") && !t.contains("ancient.txt"), "the day count is capped at a year: {t}");
}

#[test]
fn a_reader_that_stops_early_never_makes_the_program_panic() {
    // `nexus scan ~/Code | head -5` is ordinary shell use. The reader closes the pipe after a few
    // bytes; the program must leave quietly, not print a Rust panic with a backtrace hint.
    let e = env();
    for i in 0..4000 {
        w(&e.root, &format!("scan/file{i}.txt"), b"x");
    }
    let dir = scan_dir(&e);
    let cases: Vec<Vec<&str>> = vec![
        vec!["scan", &dir],
        vec!["--json", "scan", &dir],
        vec!["dupes", &dir],
        vec!["search", "file", &dir],
        vec!["--json", "search", "file", &dir],
        vec!["recent", &dir],
        vec!["backup", &dir],
        vec!["hygiene", &dir],
        vec!["images", &dir],
        vec!["projects", &dir],
        vec!["secrets", &dir],
        vec!["similar", &dir],
        vec!["folders", &dir],
    ];
    for args in cases {
        let mut child = nexus()
            .args(["--data-dir", e.data.to_str().unwrap(), "--cache", e.data.join("cache.db").to_str().unwrap()])
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // read one byte, then hang up, like `| head -c1`
        {
            use std::io::Read;
            let mut out = child.stdout.take().unwrap();
            let mut one = [0u8; 1];
            let _ = out.read(&mut one);
        } // the read end is closed here
        let o = child.wait_with_output().unwrap();
        let errtext = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!errtext.contains("panicked") && !errtext.contains("RUST_BACKTRACE"), "{args:?} panicked on a closed pipe:\n{errtext}");
    }
}

#[test]
fn json_flag_gives_json_for_rules_list_and_for_undo() {
    let e = env();
    let rules = e.root.join("rules.json");
    let watch = e.root.join("watch");
    w(&e.root, "watch/a.pdf", b"x");
    let body = serde_json::json!({ "rules": [{ "name": "PDFs", "enabled": true, "watch": watch, "extensions": ["pdf"],
        "name_contains": [], "older_than_days": null, "min_size_mb": null, "move_to": e.root.join("out") }] });
    fs::write(&rules, body.to_string()).unwrap();
    let r = rules.to_str().unwrap();

    // rules list
    let o = run(&e, &["--json", "rules", "--file", r, "list"]);
    assert!(o.status.success(), "{}", err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("rules list --json must be JSON");
    assert_eq!(v["rules"][0]["name"], "PDFs");
    assert_eq!(v["rules"][0]["enabled"], true);

    // undo and undo-file
    w(&e.root, "scan/x.txt", b"one");
    w(&e.root, "scan/y.txt", b"two");
    let arch = e.root.join("arch");
    let x = e.root.join("scan/x.txt");
    let y = e.root.join("scan/y.txt");
    let o = run(&e, &["archive", "--root", &scan_dir(&e), "--to", arch.to_str().unwrap(), "--yes", x.to_str().unwrap(), y.to_str().unwrap()]);
    let id = out(&o).lines().find_map(|l| l.strip_prefix("Moved 2 files. Batch id: ")).expect("batch id").trim().to_string();
    let o = run(&e, &["--json", "undo-file", arch.to_str().unwrap(), &id, x.to_str().unwrap()]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("undo-file --json must be JSON");
    assert_eq!(v["restored"], 1);
    let o = run(&e, &["--json", "undo", arch.to_str().unwrap(), &id]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("undo --json must be JSON");
    assert_eq!(v["restored"], 1);
    assert!(v["failed"].is_array());
    assert!(x.exists() && y.exists());
}

// ---------------------------------------------------------------- verify / find / rebuildable

fn age(p: &Path, days: u64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

#[test]
fn verify_exit_code_and_output_say_whether_the_copy_matches() {
    let e = env();
    w(&e.root, "a/one.txt", b"1");
    w(&e.root, "b/one.txt", b"1");
    let (a, b) = (e.root.join("a"), e.root.join("b"));
    let o = run(&e, &["verify", a.to_str().unwrap(), b.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("The copy matches"), "{}", out(&o));
    // now make them differ
    w(&e.root, "a/two.txt", b"2");
    w(&e.root, "b/one.txt", b"changed");
    w(&e.root, "b/extra.txt", b"x");
    let o = run(&e, &["verify", a.to_str().unwrap(), b.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "a copy that does not match must exit 1");
    let t = out(&o);
    assert!(t.contains("Missing from the copy (1)") && t.contains("two.txt"), "{t}");
    assert!(t.contains("Different content (1)") && t.contains("one.txt"), "{t}");
    assert!(t.contains("Only in the copy (1)") && t.contains("extra.txt"), "{t}");
    assert!(t.contains("Nothing was changed in either folder"));
}

#[test]
fn verify_json_is_valid_json_and_errors_exit_2_with_a_plain_message() {
    let e = env();
    w(&e.root, "a/x.txt", b"1");
    w(&e.root, "b/x.txt", b"1");
    let (a, b) = (e.root.join("a"), e.root.join("b"));
    let o = run(&e, &["--json", "verify", a.to_str().unwrap(), b.to_str().unwrap()]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("valid JSON");
    assert_eq!(v["identical"], true);
    assert_eq!(v["same"], 1);
    let o = run(&e, &["verify", a.to_str().unwrap(), a.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("same folder"), "{}", err(&o));
    let o = run(&e, &["verify", a.to_str().unwrap(), e.root.join("nope").to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("Not a readable folder"), "{}", err(&o));
}

#[test]
fn find_lists_archived_files_with_the_exact_restore_command_and_json() {
    let e = env();
    let arch = e.root.join("arch");
    w(&e.root, "scan/Budget 2025.xlsx", b"b");
    w(&e.root, "scan/other.txt", b"o");
    let f = e.root.join("scan/Budget 2025.xlsx");
    let o = run(&e, &["archive", "--root", &scan_dir(&e), "--to", arch.to_str().unwrap(), "--yes", f.to_str().unwrap()]);
    assert!(o.status.success(), "{}", err(&o));
    let o = run(&e, &["find", "budget", "--archive", arch.to_str().unwrap()]);
    assert!(o.status.success(), "{}", err(&o));
    let t = out(&o);
    assert!(t.contains("Budget 2025.xlsx") && t.contains("now at") && t.contains("nexus undo-file"), "{t}");
    let o = run(&e, &["--json", "find", "budget", "--archive", arch.to_str().unwrap()]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("valid JSON");
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["missing"], false);
    // the printed restore command really restores it
    let id = v[0]["batch_id"].as_str().unwrap().to_string();
    let o = run(&e, &["undo-file", arch.to_str().unwrap(), &id, f.to_str().unwrap()]);
    assert!(o.status.success(), "{}{}", out(&o), err(&o));
    assert!(f.exists());
    let o = run(&e, &["find", "budget", "--archive", arch.to_str().unwrap()]);
    assert!(out(&o).contains("Nothing archived matches"), "a restored file is no longer listed: {}", out(&o));
}

#[test]
fn find_with_nothing_archived_or_an_empty_query_says_so_and_does_not_fail() {
    let e = env();
    let o = run(&e, &["find", "anything", "--archive", e.root.join("none").to_str().unwrap()]);
    assert!(o.status.success());
    assert!(out(&o).contains("Nothing archived matches"));
    let o = run(&e, &["find", "", "--archive", e.root.join("none").to_str().unwrap()]);
    assert!(o.status.success());
}

#[test]
fn rebuildable_lists_old_dependency_folders_with_the_rebuild_command_and_changes_nothing() {
    let e = env();
    w(&e.root, "scan/old/package.json", b"{}");
    w(&e.root, "scan/old/package-lock.json", b"{}");
    w(&e.root, "scan/old/node_modules/dep/index.js", &vec![1u8; 200_000]);
    w(&e.root, "scan/fresh/package.json", b"{}");
    w(&e.root, "scan/fresh/node_modules/dep/index.js", &vec![1u8; 200_000]);
    for rel in ["scan/old/package.json", "scan/old/package-lock.json", "scan/old/node_modules/dep/index.js"] {
        age(&e.root.join(rel), 300);
    }
    let before: Vec<_> = walk_names(&e.root.join("scan"));
    let o = run(&e, &["rebuildable", &scan_dir(&e), "--min-mb", "0"]);
    assert!(o.status.success(), "{}", err(&o));
    // Paths are printed with the system's own separator, so compare with one spelling.
    let t = out(&o).replace('\\', "/");
    assert!(t.contains("old/node_modules") && t.contains("npm ci"), "{t}");
    assert!(!t.contains("fresh/node_modules"), "a project touched today must not be listed: {t}");
    assert!(t.contains("never deletes"), "{t}");
    assert_eq!(before, walk_names(&e.root.join("scan")), "nothing may change");
    let o = run(&e, &["--json", "rebuildable", &scan_dir(&e), "--min-mb", "0", "--days", "30"]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("valid JSON");
    assert_eq!(v["items"].as_array().unwrap().len(), 1);
    assert_eq!(v["items"][0]["kind"], "node_modules");
    // the size threshold filters
    let o = run(&e, &["rebuildable", &scan_dir(&e), "--min-mb", "500"]);
    assert!(out(&o).contains("No rebuildable folders"), "{}", out(&o));
}

fn walk_names(p: &Path) -> Vec<String> {
    let mut v = Vec::new();
    let mut st = vec![p.to_path_buf()];
    while let Some(d) = st.pop() {
        for en in fs::read_dir(&d).unwrap().flatten() {
            let q = en.path();
            // symlink_metadata: a link (even a dead one) is described, never followed
            let m = fs::symlink_metadata(&q).unwrap();
            if m.is_dir() {
                st.push(q)
            } else {
                v.push(format!("{}:{}:{:?}", q.display(), m.len(), m.modified().unwrap()))
            }
        }
    }
    v.sort();
    v
}

#[test]
fn the_new_scanning_commands_refuse_to_run_without_a_folder() {
    let e = env();
    let o = run(&e, &["rebuildable"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("at least one folder"), "{}", err(&o));
    let o = run(&e, &["verify", "only-one"]);
    assert!(!o.status.success(), "verify needs two folders");
}

// ---------------------------------------------------------------- tidy / disk-map

#[test]
fn tidy_lists_empty_folders_empty_files_and_changes_nothing() {
    let e = env();
    fs::create_dir_all(e.root.join("scan/empty/inner")).unwrap();
    w(&e.root, "scan/zero.txt", b"");
    w(&e.root, "scan/keep/real.txt", b"data");
    #[cfg(unix)]
    std::os::unix::fs::symlink("/not/there/at/all", e.root.join("scan/dead")).unwrap();
    let before = walk_names(&e.root.join("scan"));
    let o = run(&e, &["tidy", &scan_dir(&e)]);
    assert!(o.status.success(), "{}", err(&o));
    let t = out(&o).replace('\\', "/");
    assert!(t.contains("[empty folder] ") && t.contains("scan/empty"), "{t}");
    assert!(!t.contains("empty/inner"), "a chain is one entry, the outermost: {t}");
    assert!(t.contains("[empty file  ] ") && t.contains("scan/zero.txt"), "{t}");
    assert!(!t.contains("real.txt") && !t.contains("scan/keep"), "{t}");
    #[cfg(unix)]
    assert!(t.contains("[broken link ] ") && t.contains("points at: /not/there/at/all"), "{t}");
    assert!(t.contains("Nothing was changed"), "{t}");
    assert_eq!(before, walk_names(&e.root.join("scan")), "nothing may change");
    // an empty/clean folder says so
    fs::create_dir_all(e.root.join("clean")).unwrap();
    w(&e.root, "clean/a.txt", b"x");
    let o = run(&e, &["tidy", e.root.join("clean").to_str().unwrap()]);
    assert!(out(&o).contains("Nothing to tidy"), "{}", out(&o));
}

#[test]
fn tidy_json_is_valid_and_the_command_needs_a_folder() {
    let e = env();
    fs::create_dir_all(e.root.join("scan/e")).unwrap();
    let o = run(&e, &["--json", "tidy", &scan_dir(&e)]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("valid JSON");
    assert_eq!(v["empty_folders"], 1);
    assert_eq!(v["items"][0]["kind"], "empty_folder");
    let o = run(&e, &["tidy"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn disk_map_shows_a_folder_biggest_first_with_percentages_and_can_drill_in() {
    let e = env();
    w(&e.root, "scan/big/a.bin", &vec![1u8; 30_000]);
    w(&e.root, "scan/big/deep/b.bin", &vec![1u8; 10_000]);
    w(&e.root, "scan/small.txt", &vec![1u8; 1_000]);
    let o = run(&e, &["disk-map", &scan_dir(&e)]);
    assert!(o.status.success(), "{}", err(&o));
    let t = out(&o);
    let big = t.find("big/").expect(&t);
    let small = t.find("small.txt").expect(&t);
    assert!(big < small, "biggest first: {t}");
    assert!(t.contains("97.6%") || t.contains("97.5%"), "percentages: {t}");
    assert!(t.contains("(2 files)"), "{t}");
    // drill into a sub-folder of the scanned one
    let sub = e.root.join("scan/big");
    let o = run(&e, &["disk-map", sub.to_str().unwrap(), "--root", &scan_dir(&e)]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("a.bin") && out(&o).contains("deep/"), "{}", out(&o));
    // a folder outside the scanned one is refused
    let o = run(&e, &["disk-map", e.root.join("data").to_str().unwrap(), "--root", &scan_dir(&e)]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("not inside the scanned folder"), "{}", err(&o));
    // json
    let o = run(&e, &["--json", "disk-map", &scan_dir(&e)]);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("valid JSON");
    assert_eq!(v["total_files"], 3);
    assert_eq!(v["entries"][0]["name"], "big");
}

// ---------------------------------------------------------------- report, old files, archive check, protect, settings file

fn json_of(o: &Output) -> serde_json::Value {
    serde_json::from_str(&out(o)).unwrap_or_else(|e| panic!("not JSON: {e}\n{}\n{}", out(o), err(o)))
}

#[test]
fn report_prints_the_same_summary_the_app_exports_and_needs_a_folder() {
    let e = env();
    w(&e.root, "scan/a/same.txt", b"identical-content");
    w(&e.root, "scan/b/same copy.txt", b"identical-content");
    w(&e.root, "scan/proj/package.json", b"{}");
    let o = run(&e, &["report", &scan_dir(&e)]);
    assert!(o.status.success(), "{}", err(&o));
    let t = out(&o);
    assert!(t.starts_with("NEXUS scan summary"), "{t}");
    assert!(t.contains("Files scanned: 3") && t.contains("1 set of duplicate files") && t.contains("1 project"), "{t}");
    assert!(!t.contains("identical-content"), "a summary never prints file contents");
    let v = json_of(&run(&e, &["--json", "report", &scan_dir(&e)]));
    assert_eq!((v["files"].as_u64(), v["duplicate_sets"].as_u64(), v["projects"].as_u64()), (Some(3), Some(1), Some(1)), "{v}");
    let o = run(&e, &["report"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("at least one folder"));
    // CSV kinds go to standard output, ready to redirect into a file
    let o = run(&e, &["report", "--kind", "duplicates", &scan_dir(&e)]);
    assert!(out(&o).starts_with("group,size_bytes,wasted_bytes,copies,path"), "{}", out(&o));
    assert!(!out(&o).starts_with('\u{feff}'), "no byte order mark on a pipe");
    assert!(run(&e, &["report", "--kind", "nope", &scan_dir(&e)]).status.code().is_some_and(|c| c != 0));
}

#[test]
fn old_lists_big_untouched_files_and_nothing_else() {
    let e = env();
    w(&e.root, "scan/new.bin", &vec![1u8; 2 * 1024 * 1024]);
    w(&e.root, "scan/old.bin", &vec![2u8; 3 * 1024 * 1024]);
    w(&e.root, "scan/small_old.txt", b"x");
    for n in ["old.bin", "small_old.txt"] {
        let f = fs::OpenOptions::new().write(true).open(e.root.join("scan").join(n)).unwrap();
        f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(900 * 86_400)).unwrap();
    }
    let o = run(&e, &["old", &scan_dir(&e), "--min-mb", "1", "--days", "365"]);
    assert!(o.status.success(), "{}", err(&o));
    let t = out(&o);
    assert!(t.contains("old.bin") && !t.contains("new.bin") && !t.contains("small_old"), "{t}");
    let v = json_of(&run(&e, &["--json", "old", &scan_dir(&e), "--min-mb", "1", "--days", "365"]));
    assert_eq!(v["total"], 1);
    assert!(run(&e, &["old", &scan_dir(&e), "--min-mb", "99999999999", "--days", "99999999999"]).status.success(), "silly values are clamped");
    assert!(fs::metadata(e.root.join("scan/old.bin")).is_ok(), "nothing is moved");
}

#[test]
fn check_archive_reports_a_clean_archive_then_a_changed_file_and_exits_nonzero() {
    let e = env();
    w(&e.root, "scan/a.txt", b"hello");
    let arch = e.root.join("arch");
    let o = run(&e, &["archive", "--root", &scan_dir(&e), "--to", arch.to_str().unwrap(), "--yes", e.root.join("scan/a.txt").to_str().unwrap()]);
    assert!(o.status.success(), "{}{}", out(&o), err(&o));
    let o = run(&e, &["check-archive", arch.to_str().unwrap()]);
    assert!(o.status.success(), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("1 file") && out(&o).to_lowercase().contains("all"), "{}", out(&o));
    let archived = walk_one(&arch);
    fs::write(&archived, b"HELLO").unwrap();
    let o = run(&e, &["check-archive", arch.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "a problem is a non-zero exit so scripts notice");
    assert!(out(&o).contains("CHANGED"), "{}", out(&o));
    assert_eq!(fs::read(&archived).unwrap(), b"HELLO", "it only reports");
    let v = json_of(&run(&e, &["--json", "check-archive", arch.to_str().unwrap()]));
    assert_eq!(v["changed"].as_array().unwrap().len(), 1);
}

fn walk_one(dir: &Path) -> PathBuf {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".nexus-")) {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else {
                return p;
            }
        }
    }
    panic!("no file in {dir:?}");
}

#[test]
fn protect_adds_lists_and_removes_folders_and_a_scan_then_skips_them() {
    let e = env();
    w(&e.root, "scan/open/a.txt", b"1");
    w(&e.root, "scan/private/b.txt", b"2");
    let private = e.root.join("scan/private");
    let o = run(&e, &["protect", "add", private.to_str().unwrap()]);
    assert!(o.status.success(), "{}", err(&o));
    let o = run(&e, &["protect", "list"]);
    assert!(out(&o).contains("private"), "{}", out(&o));
    let v = json_of(&run(&e, &["--json", "scan", &scan_dir(&e)]));
    assert_eq!(v["files_scanned"], 1, "the protected folder is not listed: {v}");
    assert!(run(&e, &["protect", "add", "/definitely/not/here"]).status.code().is_some_and(|c| c != 0));
    let o = run(&e, &["protect", "remove", private.to_str().unwrap()]);
    assert!(o.status.success());
    assert!(out(&run(&e, &["protect", "list"])).contains("No protected"));
    let v = json_of(&run(&e, &["--json", "scan", &scan_dir(&e)]));
    assert_eq!(v["files_scanned"], 2);
}

#[test]
fn archiving_from_a_protected_folder_is_refused_on_the_command_line() {
    let e = env();
    w(&e.root, "scan/private/b.txt", b"2");
    let private = e.root.join("scan/private");
    run(&e, &["protect", "add", private.to_str().unwrap()]);
    let arch = e.root.join("arch");
    let o = run(&e, &["archive", "--root", &scan_dir(&e), "--to", arch.to_str().unwrap(), "--yes", private.join("b.txt").to_str().unwrap()]);
    assert!(out(&o).contains("protected"), "{}{}", out(&o), err(&o));
    assert!(private.join("b.txt").exists(), "never moved");
}

#[test]
fn a_damaged_protected_list_stops_scans_tidy_and_archive_and_is_left_alone() {
    let e = env();
    w(&e.root, "scan/private/b.txt", b"2");
    fs::create_dir_all(&e.data).unwrap();
    let bad = e.data.join("protected.json");
    fs::write(&bad, "{ broken").unwrap();
    for args in [vec!["scan", &*scan_dir(&e)], vec!["tidy", &*scan_dir(&e)], vec!["protect", "add", &*scan_dir(&e)]] {
        let o = run(&e, &args);
        assert!(!o.status.success(), "{args:?} must refuse: {}{}", out(&o), err(&o));
        assert!(err(&o).contains("protected"), "{}", err(&o));
    }
    assert_eq!(fs::read_to_string(&bad).unwrap(), "{ broken");
}

#[test]
fn settings_export_and_import_move_rules_and_the_update_choice_but_never_the_consent_switches() {
    let e = env();
    let rules = e.root.join("rules.json");
    let (watch, out_dir) = (e.root.join("dl"), e.root.join("out"));
    fs::create_dir_all(&watch).unwrap();
    let r = serde_json::json!({"rules":[{"name":"PDFs","enabled":true,"watch":watch,"extensions":["pdf"],"move_to":out_dir}]});
    fs::write(&rules, r.to_string()).unwrap();
    let file = e.root.join("bundle.json");
    let o = run(&e, &["rules", "--file", rules.to_str().unwrap(), "list"]);
    assert!(o.status.success());
    let o = run(&e, &["settings", "export", file.to_str().unwrap(), "--rules-file", rules.to_str().unwrap()]);
    assert!(o.status.success(), "{}", err(&o));
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("PDFs") && !text.contains("secret_scan") && !text.contains("weekly_summary"), "{text}");
    // Importing into a clean place adds the rule, switched off.
    let rules2 = e.root.join("rules2.json");
    let o = run(&e, &["settings", "import", file.to_str().unwrap(), "--rules-file", rules2.to_str().unwrap()]);
    assert!(o.status.success(), "{}", err(&o));
    let v = json_of(&run(&e, &["--json", "rules", "--file", rules2.to_str().unwrap(), "list"]));
    assert_eq!(v["rules"][0]["enabled"], false);
    // A file that tries to switch on the secret check is refused whole.
    let evil = e.root.join("evil.json");
    fs::write(&evil, r#"{"nexus_bundle":1,"settings":{"secret_scan_enabled":true}}"#).unwrap();
    let o = run(&e, &["settings", "import", evil.to_str().unwrap(), "--rules-file", rules2.to_str().unwrap()]);
    assert!(!o.status.success());
    let s = json_of(&run(&e, &["--json", "settings", "show"]));
    assert_eq!(s["secret_scan_enabled"], false);
    // Export never overwrites: a second save goes beside the first.
    let before = fs::read_to_string(&file).unwrap();
    let o = run(&e, &["settings", "export", file.to_str().unwrap(), "--rules-file", rules.to_str().unwrap()]);
    assert!(o.status.success() && out(&o).contains("already exists"), "{}{}", out(&o), err(&o));
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
    assert!(e.root.join("bundle (2).json").exists());
}

#[test]
fn near_names_are_part_of_the_similar_command() {
    let e = env();
    w(&e.root, "scan/quarterly_report.docx", b"1");
    w(&e.root, "scan/quarterly_reprot.docx", b"2");
    w(&e.root, "scan/IMG_0001.jpg", b"3");
    w(&e.root, "scan/IMG_0002.jpg", b"4");
    let o = run(&e, &["similar", &scan_dir(&e)]);
    let t = out(&o);
    assert!(t.contains("NearName") && t.contains("quarterly_reprot"), "{t}");
    assert!(!t.contains("IMG_0001"), "a numbered series is not a near name: {t}");
}
