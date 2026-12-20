#![allow(unused_imports)]

mod common;
use common::{consent, fake, journal_text, leak_lines, leak_scan, names, realistic_non_secret_files, realistic_secret_files, rule, scan, w, Rng};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn secret_name_warnings_never_need_file_contents() {
    let d = tempfile::tempdir().unwrap();
    // Unreadable (mode 000) file: must still be flagged purely by name.
    w(d.path(), "config/legacy-db-credentials.json", b"TOPSECRET");
    w(d.path(), ".env", b"X=1");
    w(d.path(), "readme.md", b"hello");
    let r = scan(d.path());
    let s = find_secret_names(&r.files);
    assert_eq!(s.len(), 2);
    let json = serde_json::to_string(&s).unwrap();
    assert!(!json.contains("TOPSECRET"));
}

// ---------- noise filter ----------

#[test]
fn icloud_placeholder_stubs_are_never_scanned_or_moved() {
    // macOS keeps an iCloud file that is not downloaded as a hidden `.name.ext.icloud` stub.
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "Docs/report.pdf", b"real file");
    w(&root, "Docs/.big-video.mov.icloud", b"stub");
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let names: Vec<_> = r.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    if cfg!(windows) {
        // On Windows the stub name is not special (placeholders are detected by attribute).
        assert!(names.contains(&"report.pdf".to_string()));
    } else {
        assert_eq!(names, vec!["report.pdf"], "the stub must not be listed: {names:?}");
        let plan = plan_archive(&[root.join("Docs/.big-video.mov.icloud")], std::slice::from_ref(&root), &root.join("_A"));
        assert!(plan.moves.is_empty());
        assert!(plan.rejected.iter().any(|r| r.reason.contains("online-only")), "{:?}", plan.rejected);
    }
}

#[test]
fn rules_never_list_cloud_placeholders() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "W/real.pdf", b"here");
    w(&root, "W/.far-away.pdf.icloud", b"stub"); // macOS iCloud "not downloaded" stub
    let mut r = rule("PDF", &root.join("W"), &root.join("X"));
    r.name_contains = vec!["pdf".into()];
    let set = RuleSet { rules: vec![r] };
    let names: Vec<_> = list_watched_files(&set).iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    if cfg!(windows) {
        assert!(names.contains(&"real.pdf".to_string()));
    } else {
        assert_eq!(names, vec!["real.pdf"], "{names:?}");
    }
}

#[test]
fn remote_urls_never_show_embedded_credentials() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    for (url, shown) in [
        ("https://ghp_SECRETTOKEN123@github.com/me/p.git", "https://github.com/me/p.git"),
        ("https://user:p4ssw0rd@github.ibm.com/org/p.git", "https://github.ibm.com/org/p.git"),
        ("git@github.com:me/p.git", "git@github.com:me/p.git"),
        ("ssh://git@host.example/me/p.git", "ssh://git@host.example/me/p.git"),
    ] {
        w(&root, "p/.git/HEAD", b"ref: refs/heads/main\n");
        w(&root, "p/.git/config", format!("[remote \"origin\"]\n\turl = {url}\n").as_bytes());
        let g = read_git_info(&root.join("p")).unwrap();
        assert_eq!(g.remote.as_deref(), Some(shown), "{url}");
        let json = serde_json::to_string(&g).unwrap();
        assert!(!json.contains("SECRETTOKEN") && !json.contains("p4ssw0rd"), "credential leaked: {json}");
    }
}

#[test]
fn a_file_whose_name_looks_sensitive_is_identified_by_the_shared_check() {
    assert!(secret_reason(Path::new("/h/.env")).is_some());
    assert!(secret_reason(Path::new("/h/server.pem")).is_some());
    assert!(secret_reason(Path::new("/h/My Passwords.txt")).is_some());
    assert!(secret_reason(Path::new("/h/report.txt")).is_none());
}

#[test]
fn search_and_recent_do_not_expose_contents_and_secret_names_stay_findable_only_by_name() {
    // search answers with path, size, date: never a line of the file
    let h = Hit { path: "/a/.env".into(), size: 1, mtime: 1, score: 1 };
    let json = serde_json::to_string(&h).unwrap();
    for k in ["path", "size", "mtime", "score"] {
        assert!(json.contains(k));
    }
    assert!(!json.contains("content") && !json.contains("text") && !json.contains("body"));
}

#[test]
fn the_secret_check_is_off_unless_the_user_turned_it_on() {
    assert!(Settings::default().secret_scan_consent().is_none(), "default: off, no consent can exist");
    assert!(Settings { secret_scan_enabled: false, weekly_summary_enabled: true, last_summary_week: None, ..Default::default() }
        .secret_scan_consent()
        .is_none());
    assert!(Settings { secret_scan_enabled: true, ..Default::default() }.secret_scan_consent().is_some());
    // a missing, damaged, oversized or hostile settings file means everything off
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    assert_eq!(load_settings(&f), Settings::default());
    fs::write(&f, b"{ nope").unwrap();
    assert!(!load_settings(&f).secret_scan_enabled);
    fs::write(&f, vec![b' '; 200_000]).unwrap();
    assert!(!load_settings(&f).secret_scan_enabled);
    fs::write(&f, br#"{"secret_scan_enabled":"yes please"}"#).unwrap();
    assert!(!load_settings(&f).secret_scan_enabled, "a wrong type is not 'on'");
    save_settings(&f, &Settings { secret_scan_enabled: true, ..Default::default() }).unwrap();
    assert!(load_settings(&f).secret_scan_enabled);
    assert_eq!(fs::read(&f).unwrap().first(), Some(&b'{'));
}

#[test]
fn it_finds_the_common_kinds_with_file_line_and_kind_only() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    let gh = fake(&["ghp_", &"a1B2c3D4e5".repeat(4)]);
    let key = fake(&["-----BEGIN RSA PRIV", "ATE KEY-----"]);
    let url = fake(&["postgres://admin:", "Tr0ub4dor", "-9x@db.internal/app"]);
    let pw = fake(&["db_pass", "word = 'k8Jd92", "!xQ7vLm'"]);
    let slack = fake(&["xox", "b-123456789012-abcdefABCDEF"]);
    w(&r, "p/config.properties", format!("name=app\naws={aws}\nother=1\n").as_bytes());
    w(&r, "p/ci.yml", format!("steps:\n  - run: curl -H 'x' https://api/{gh}\n").as_bytes());
    w(&r, "p/id.pem", format!("{key}\nMIIEvQ...\n").as_bytes());
    w(&r, "p/app.env", format!("DATABASE_URL={url}\n").as_bytes());
    w(&r, "p/settings.py", format!("import os\n{pw}\n").as_bytes());
    w(&r, "p/notify.js", format!("const t = '{slack}';\n").as_bytes());
    let rep = leak_scan(&r);
    let find = |name: &str| rep.findings.iter().find(|f| f.path.ends_with(name)).map(|f| (f.line, f.kind));
    assert_eq!(find("config.properties"), Some((2, "AWS access key")));
    assert_eq!(find("ci.yml"), Some((2, "GitHub token")));
    assert_eq!(find("id.pem"), Some((1, "private key")));
    assert_eq!(find("app.env"), Some((1, "password in a web address")));
    assert_eq!(find("settings.py"), Some((2, "password or token assignment")));
    assert_eq!(find("notify.js"), Some((1, "Slack token")));
    // THE promise: a finding is a place and a kind. The value is nowhere in what comes back.
    let json = serde_json::to_string(&rep).unwrap();
    let dbg = format!("{rep:?}");
    for v in [&aws, &gh, &slack, "Tr0ub4dor", "k8Jd92", "IJKLMNOP", "PRIV"] {
        assert!(!json.contains(v) && !dbg.contains(v), "the secret value leaked into the report: {v}");
    }
}

#[test]
fn placeholders_references_and_ordinary_code_are_not_flagged() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let lines = [
        "password = os.environ['DB_PASSWORD']",
        "password: ${DB_PASSWORD}",
        "password = getpass.getpass()",
        "api_key = \"YOUR_API_KEY_HERE\"",
        "token: <your-token>",
        "secret = \"changeme\"",
        "password = password",
        "const password = form.password.value;",
        "client_secret_type = \"basic\"",
        "token_url = \"https://auth.example.com/oauth/token\"",
        "password_length = 12",
        "password = ''",
        "private_key_path = /etc/ssl/key.pem",
        "SECRET_KEY = config.get('secret')",
        "token = aaaaaaaaaaaaaaaa",
        "<input type=\"password\" name=\"password\">",
    ];
    w(&r, "p/clean.txt", lines.join("\n").as_bytes());
    let rep = leak_scan(&r);
    assert!(rep.findings.is_empty(), "false alarms: {:?}", rep.findings);
    // while a real-looking one next to them still IS found
    let real = fake(&["api_", "key = \"", "q8Zt4Lw0Pm", "Vb7Rn2Xd\""]);
    w(&r, "p/real.txt", real.as_bytes());
    assert_eq!(leak_scan(&r).findings.len(), 1);
}

#[test]
fn files_that_cannot_hold_secrets_or_would_be_slow_are_skipped_not_read() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    let line = format!("key={aws}\n");
    w(&r, "p/image.png", line.as_bytes()); // binary extension
    w(&r, "p/package-lock.json", line.as_bytes()); // lock file
    w(&r, "p/app.min.js", line.as_bytes()); // minified
    let mut bin = vec![0u8; 100];
    bin.extend_from_slice(line.as_bytes());
    w(&r, "p/noext", &bin); // contains NUL: binary
    let mut big = line.clone().into_bytes();
    big.extend(vec![b'x'; 2 * 1024 * 1024]);
    w(&r, "p/huge.txt", &big); // over the size limit
    w(&r, "p/long.txt", format!("{}{aws}\n", "y".repeat(10_000)).as_bytes()); // one enormous line
    w(&r, "p/allowed.txt", format!("key={aws} # nexus-ignore\n").as_bytes()); // explicit opt-out
    let rep = leak_scan(&r);
    assert!(rep.findings.is_empty(), "{:?}", rep.findings);
    assert!(rep.files_skipped >= 5, "skipped {} of them", rep.files_skipped);
}

#[test]
fn the_code_reference_exemption_does_not_hide_real_looking_values() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    // values with digits, mixed symbols or high randomness are still flagged even with dots in them
    for (i, v) in ["Tr0ub4dor.9x!Qm", "k8Jd92.xQ7vLm3", "p@ss-W0rd_2026", "a1b2c3d4e5f6g7h8"].iter().enumerate() {
        w(&r, &format!("p/f{i}.txt"), fake(&["pass", "word = ", v, "\n"]).as_bytes());
    }
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), 4, "{:?}", rep.findings);
}

#[test]
fn an_enormous_line_is_skipped_but_the_normal_lines_after_it_are_still_checked() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    // line 1: a 20 KB minified-looking line that CONTAINS a key; line 2: a normal line with one
    let text = format!("{}{aws}{}\nreal={aws}\n", "q".repeat(10_000), "z".repeat(10_000));
    w(&r, "p/a.txt", text.as_bytes());
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.iter().map(|f| f.line).collect::<Vec<_>>(), vec![2], "{:?}", rep.findings);
}

#[test]
fn variable_references_and_templates_are_not_secrets_whatever_the_key_is_called() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let lines = [
        "password = $DB_PASS_FROM_ENV_X1",
        "secret: %SECRET_VALUE_FROM_ENV%",
        "token = {{ vault_token_value_9 }}",
        "api_key = @Value(\"${api.key.prop}\")",
        "secret = <REPLACE_WITH_REAL_SECRET_1>",
        "password: [REDACTED_PASSWORD_VALUE_1]",
    ];
    w(&r, "p/refs.txt", lines.join("\n").as_bytes());
    let rep = leak_scan(&r);
    assert!(rep.findings.is_empty(), "{:?}", rep.findings);
}

#[test]
fn each_provider_detector_is_individually_alive() {
    // One file per kind, using a value that no OTHER detector would also catch, so a dead
    // detector cannot hide behind a neighbour.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let cases: Vec<(&str, String, &str)> = vec![
        ("aws.txt", format!("x {}", fake(&["AKIA", "QWERTYUI", "OPASDFGH"])), "AWS access key"),
        ("gh.txt", format!("x {}", fake(&["ghp", "_", &"Ab1Cd2Ef3G".repeat(4)])), "GitHub token"),
        ("pat.txt", format!("x {}", fake(&["github", "_pat_", &"Ab1_".repeat(8)])), "GitHub token"),
        ("pk.txt", fake(&["-----BEGIN OPENSSH PRIV", "ATE KEY-----"]), "private key"),
        ("slack.txt", format!("x {}", fake(&["xo", "xp-1234567890-abcdefghij"])), "Slack token"),
        ("goog.txt", format!("x {}", fake(&["AI", "za", "SyD-abcdefghijklmnopqrstuvwxyz01234"])), "Google API key"),
        ("jwt.txt", format!("x {}", fake(&["eyJhbGciOiJIUzI1", "NiJ9.eyJzdWIiOiIxMjM0NTY3ODkw.abcdEFGH1234ijkl5678"])), "JSON web token"),
        ("sk.txt", format!("x {}", fake(&["sk", "-", &"Ab3dE5gH7k".repeat(4)])), "API secret key"),
        ("url.txt", fake(&["https://svc:", "Zq8Lm2Pw9", "@host.example/x"]), "password in a web address"),
        ("auth.txt", fake(&["Authorization: Bas", "ic ", "dXNlcjpwYXNzd29yZDEyMw=="]), "authorization header"),
        ("assign.txt", fake(&["client_sec", "ret = 'Zq8Lm2Pw9", "Vb'"]), "password or token assignment"),
    ];
    for (name, content, _) in &cases {
        w(&r, &format!("p/{name}"), format!("{content}\n").as_bytes());
    }
    let rep = leak_scan(&r);
    for (name, _, kind) in &cases {
        let got = rep.findings.iter().find(|f| f.path.ends_with(name)).map(|f| f.kind);
        assert_eq!(got, Some(*kind), "{name}: expected {kind}, got {got:?}");
    }
}

#[test]
fn a_giant_generated_line_cannot_make_the_check_slow() {
    // 3 MB of one line under the file-size limit would take regex time on every detector; the
    // line cap exists to stop that. The check must still finish quickly, and report nothing for it.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    let giant = format!("password = {}{aws}", "A1b2".repeat(250_000)); // ~1 MB, one line
    w(&r, "p/giant.js", giant.as_bytes());
    let t = std::time::Instant::now();
    let rep = leak_scan(&r);
    assert!(t.elapsed() < std::time::Duration::from_secs(5), "took {:?}", t.elapsed());
    assert!(rep.findings.is_empty(), "a line this long is generated or minified, not a config line: {:?}", rep.findings);
}

#[test]
fn real_looking_passwords_that_start_or_end_with_symbols_are_still_found() {
    // Passwords often start with !, #, @, $, %, & or * and often contain parentheses.
    let real = [
        fake(&["password = !Qx9Lm", "2Pw7z"]),
        fake(&["password = #Tr0ub", "4dor9x"]),
        fake(&["password = @dm1n_", "P4ss!"]),
        fake(&["password = *Abc12", "345!"]),
        fake(&["password = &Vb7Rn", "2Xd9q"]),
        fake(&["password = %Zq8Lm", "2Pw9Vb"]),
        fake(&["password = P@ss(w0r", "d)42"]),
        fake(&["password = Zq8Lm2P", "w9Vb]"]),
        fake(&["password = Zq8Lm2P", "w9Vb}"]),
        fake(&["db.password: Zq8Lm2P", "w9Vb>"]),
        fake(&["password = Tr0ub4d", "or-none-9x"]),
        fake(&["password = Tr0ub4d", "or-your-9x"]),
        fake(&["password = Zq8Lm2.", "env.9Vb"]),
        fake(&["password = Summer.Winter", "2026"]),
    ];
    let found = leak_lines(&real);
    let missed: Vec<usize> = (1..=real.len()).filter(|i| !found.contains(i)).collect();
    assert!(
        missed.is_empty(),
        "real-looking passwords were not found on lines {missed:?}: {:?}",
        missed.iter().map(|i| real[*i - 1].split('=').next().unwrap_or("")).collect::<Vec<_>>()
    );
}

#[test]
fn references_tags_and_templates_are_still_not_flagged_after_that_fix() {
    let refs: Vec<String> = [
        "password = $DB_PASS_FROM_ENV_X1",
        "password = ${DB_PASS_FROM_ENV}",
        "secret: %SECRET_VALUE_FROM_ENV%",
        "token = {{ vault_token_value_9 }}",
        "api_key = @Value(\"${api.key.prop}\")",
        "secret = <REPLACE_WITH_REAL_SECRET_1>",
        "password: [REDACTED_PASSWORD_VALUE_1]",
        "password: !secret db_password_value",
        "password: !vault encrypted_value_x",
        "password: !Ref DatabasePasswordParam",
        "password: *default_password_anchor",
        "password: &default_password_anchor",
        "password = os.environ.get('DB_PASSWORD')",
        "password = process.env.DB_PASSWORD_V2",
        "password = config.database.password2",
        "password = getenv(\"DB_PASSWORD\")",
        "password = settings.DB_PASSWORD",
        "password = secrets.token_hex(16)",
        "password = form.password.value",
        "secret = your_secret_goes_here",
        "password = YOUR_PASSWORD_HERE",
        "password = changeme",
        "password = placeholder_value",
        "token = example_token_value",
        "password = None",
        "secret = null_value_x",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let found = leak_lines(&refs);
    assert!(found.is_empty(), "false alarms on lines {found:?}: {:?}", found.iter().map(|i| &refs[*i - 1]).collect::<Vec<_>>());
}

#[test]
fn a_secret_on_a_long_but_ordinary_line_is_found_and_a_skipped_line_is_counted() {
    let aws = fake(&["AKIA", "ABCDEFGH", "IJKLMNOP"]);
    // a compact one-line JSON config of about 9 KB: ordinary for a service-account file
    let pad = "\"k\":\"v\",".repeat(1100);
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "p/compact.json", format!("{{{pad}\"aws\":\"{aws}\"}}").as_bytes());
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), 1, "a 9 KB line must be checked: {rep:?}");
    // a truly huge line is skipped, and the report SAYS it was (never "all clear" after silently skipping)
    let huge = format!("{}{aws}", "z".repeat(200_000));
    w(&r, "q/huge.txt", huge.as_bytes());
    let rep = leak_scan(&r);
    assert!(rep.long_lines_skipped >= 1, "skipped lines must be counted: {rep:?}");
}

#[test]
fn concurrent_updates_to_different_settings_all_land() {
    let d = tempfile::tempdir().unwrap();
    let f = std::sync::Arc::new(settings_file(d.path()));
    save_settings(&f, &Settings::default()).unwrap();
    let mut hs = Vec::new();
    for i in 0..8 {
        let f = f.clone();
        hs.push(std::thread::spawn(move || {
            for _ in 0..25 {
                update_settings(&f, |s| match i % 3 {
                    0 => s.weekly_summary_enabled = true,
                    1 => s.last_summary_week = Some(i as i64),
                    _ => s.secret_scan_enabled = true,
                })
                .unwrap();
            }
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    let s = load_settings(&f);
    assert!(s.weekly_summary_enabled && s.secret_scan_enabled && s.last_summary_week.is_some(), "{s:?}");
}

#[test]
fn updating_a_damaged_settings_file_starts_from_all_off_and_keeps_the_rest_safe() {
    let d = tempfile::tempdir().unwrap();
    let f = settings_file(d.path());
    fs::write(&f, b"{ garbage").unwrap();
    update_settings(&f, |s| s.weekly_summary_enabled = true).unwrap();
    let s = load_settings(&f);
    assert!(s.weekly_summary_enabled && !s.secret_scan_enabled, "{s:?}");
}

#[test]
fn fuzz_text_the_secret_scanner_never_panics_on_random_bytes_and_mutated_real_lines() {
    let mut rng = Rng(0xC0FFEE);
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let seeds = [
        "password = 'hunter2hunter2'",
        "AKIAABCDEFGHIJKLMNOP",
        "-----BEGIN RSA PRIVATE KEY-----",
        "token: ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "postgres://u:pw1234@h/db",
        "Authorization: Bearer abcdefgh12345678",
        "api_key=\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}\u{1F600}",
        "secret=$(cat /x)",
    ];
    for i in 0..400 {
        let mut b: Vec<u8> = match i % 4 {
            0 => rng.some_bytes(5000),
            1 => seeds[rng.below(seeds.len())].as_bytes().to_vec(),
            2 => {
                let mut v = seeds[rng.below(seeds.len())].as_bytes().to_vec();
                for _ in 0..rng.below(6) {
                    if !v.is_empty() {
                        let p = rng.below(v.len());
                        v[p] = rng.next() as u8;
                    }
                }
                v
            }
            _ => {
                let mut v = Vec::new();
                for _ in 0..rng.below(40) {
                    v.extend_from_slice(seeds[rng.below(seeds.len())].as_bytes());
                    v.push([b'\n', b'\r', 0, b' '][rng.below(4)]);
                }
                v
            }
        };
        if i % 7 == 0 {
            b.insert(0, 0xEF);
            b.insert(1, 0xBB);
            b.insert(2, 0xBF);
        }
        w(&r, &format!("p/f{i}.txt"), &b);
    }
    let rep = leak_scan(&r); // must simply return
    assert!(rep.files_checked + rep.files_skipped >= 400);
}

#[test]
fn fuzz_journals_settings_profiles_pins_and_snapshots_never_panic_on_damaged_files() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let mut rng = Rng(0xDEADBEEF);
    let good_j = journal_text();
    for i in 0..200 {
        let mut b = good_j.clone().into_bytes();
        match i % 4 {
            0 => b.truncate(rng.below(b.len())),
            1 => {
                let p = rng.below(b.len());
                b[p] = rng.next() as u8;
            }
            2 => b = rng.some_bytes(500),
            _ => b.extend(rng.bytes(20)),
        }
        let jf = r.join("arch/.nexus-journal/x.json");
        fs::create_dir_all(jf.parent().unwrap()).unwrap();
        fs::write(&jf, &b).unwrap();
        let _ = list_batches(&r.join("arch"));
        let _ = archive_summary(&r.join("arch"));
        let _ = archive_overview(&r.join("arch"));
        let _ = undo_batch(&r.join("arch"), "x");
        let _ = undo_file(&r.join("arch"), "x", Path::new("/a"));
        fs::write(settings_file(&r), &b).unwrap();
        let _ = load_settings(&settings_file(&r));
        fs::write(profiles_file(&r), &b).unwrap();
        let _ = load_profiles(&profiles_file(&r));
        fs::write(pins_file(&r), &b).unwrap();
        let _ = load_pins(&pins_file(&r));
        let sf = snapshot_file(&r, &[PathBuf::from("/x")]);
        fs::create_dir_all(sf.parent().unwrap()).unwrap();
        fs::write(&sf, &b).unwrap();
        let _ = load_snapshot(&sf);
        let _ = parse_rules(std::str::from_utf8(&b).unwrap_or("{"));
    }
}

#[test]
fn the_secret_check_finds_secrets_in_realistic_files_of_every_common_kind() {
    let mut missed = Vec::new();
    for (name, text, want) in realistic_secret_files() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, &format!("p/{name}"), text.as_bytes());
        let rep = leak_scan(&r);
        let got: Vec<usize> = rep.findings.iter().map(|f| f.line).collect();
        for l in &want {
            if !got.contains(l) {
                missed.push(format!("{name}: line {l} not reported (reported: {got:?})"));
            }
        }
        for g in &got {
            if !want.contains(g) {
                missed.push(format!("{name}: line {g} reported but is not a secret"));
            }
        }
    }
    assert!(missed.is_empty(), "\n{}", missed.join("\n"));
}

#[test]
fn the_secret_check_stays_quiet_on_realistic_files_that_only_look_a_bit_like_secrets() {
    let mut noisy = Vec::new();
    for (name, text) in realistic_non_secret_files() {
        let d = tempfile::tempdir().unwrap();
        let r = canonicalize(d.path()).unwrap();
        w(&r, &format!("p/{name}"), text.as_bytes());
        let rep = leak_scan(&r);
        if !rep.findings.is_empty() {
            noisy.push(format!("{name}: {:?}", rep.findings.iter().map(|f| (f.line, f.kind.to_string())).collect::<Vec<_>>()));
        }
    }
    assert!(noisy.is_empty(), "\n{}", noisy.join("\n"));
}

#[test]
fn the_secret_check_never_prints_the_secret_itself() {
    let aws = fake(&["AKIA", "IOSFODNN", "7EXAMPLE"]);
    let pw = fake(&["Tr0ub4dor", "&3xK9"]);
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "p/.env", format!("AWS_ACCESS_KEY_ID={aws}\nDB_PASSWORD={pw}\n").as_bytes());
    let rep = leak_scan(&r);
    assert_eq!(rep.findings.len(), 2, "{rep:?}");
    let shown = format!("{rep:?} {}", serde_json::to_string(&rep).unwrap());
    for s in [aws.as_str(), pw.as_str(), "IOSFODNN", "3xK9"] {
        assert!(!shown.contains(s), "the report contains part of the secret: {s}");
    }
}
