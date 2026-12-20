#![allow(unused_imports)]

mod common;
use common::{rule, scan, w, wait_until, write_rules, HOUR};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn monitor_notices_new_files_and_removed_files() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));

    let seen = Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
    let s2 = Arc::clone(&seen);
    let m = Monitor::start(rules.clone(), std::time::Duration::from_millis(100), HOUR, move |st| {
        s2.lock().unwrap().push(st.pending);
    });
    wait_until("initial status", || !seen.lock().unwrap().is_empty());
    assert_eq!(m.status().pending, 0);

    // A new matching file appears -> pending becomes 1 without anyone asking.
    fs::write(watch.join("new.pdf"), b"x").unwrap();
    wait_until("pending to become 1", || m.status().pending == 1);

    // A non-matching file changes nothing.
    fs::write(watch.join("note.txt"), b"x").unwrap();
    // The file goes away -> back to 0.
    fs::remove_file(watch.join("new.pdf")).unwrap();
    wait_until("pending back to 0", || m.status().pending == 0);
    assert!(seen.lock().unwrap().contains(&1), "the callback saw the pending file");
    m.stop();
}

#[test]
fn a_burst_of_writes_is_debounced_into_few_checks() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));
    let m = Monitor::start(rules, std::time::Duration::from_millis(300), HOUR, |_| {});
    wait_until("first check", || m.status().checks >= 1);
    let before = m.status().checks;

    // A download-like burst: one file written 200 times in quick succession.
    let burst_started = std::time::Instant::now();
    for i in 0..200 {
        fs::write(watch.join("big.pdf"), vec![1u8; 1024 + i]).unwrap();
    }
    let burst_ms = burst_started.elapsed().as_millis() as u64;
    wait_until("the burst to be noticed", || m.status().pending == 1);
    std::thread::sleep(std::time::Duration::from_millis(800)); // let any stragglers settle
    let extra = m.status().checks - before;
    // Without debouncing every write (200) would trigger a check. A re-check is only correct
    // after a quiet gap of 300 ms, so a machine that stalls the writer can legitimately split the
    // burst into roughly one group per 300 ms the burst lasted. The bound therefore scales with
    // how long the burst really took (plus a little slack), not with a fixed guess.
    let allowed = 5 + burst_ms / 300;
    assert!((1..=allowed).contains(&extra) && extra < 100, "200 writes over {burst_ms} ms caused {extra} re-checks (allowed up to {allowed})");
    m.stop();
}

#[test]
fn the_monitor_never_moves_or_deletes_anything() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, dest, rules) = (root.join("W"), root.join("X"), root.join("rules.json"));
    w(&watch, "a.pdf", b"keep me");
    write_rules(&rules, &watch, &dest);
    let m = Monitor::start(rules, std::time::Duration::from_millis(50), HOUR, |_| {});
    wait_until("pending 1", || m.status().pending == 1);
    fs::write(watch.join("b.pdf"), b"x").unwrap();
    wait_until("pending 2", || m.status().pending == 2);
    std::thread::sleep(std::time::Duration::from_millis(300));
    m.stop();
    assert_eq!(fs::read(watch.join("a.pdf")).unwrap(), b"keep me");
    assert!(watch.join("b.pdf").exists());
    assert!(!dest.exists(), "the destination folder must not even be created");
}

#[test]
fn stop_returns_promptly_and_drop_does_not_hang() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let rules = root.join("rules.json");
    write_rules(&rules, &root.join("W"), &root.join("X"));
    let t = std::time::Instant::now();
    let m = Monitor::start(rules.clone(), std::time::Duration::from_millis(100), HOUR, |_| {});
    m.stop();
    let m2 = Monitor::start(rules, std::time::Duration::from_millis(100), HOUR, |_| {});
    drop(m2);
    assert!(t.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn the_monitor_rechecks_periodically_even_without_file_events() {
    // Age-based rules start matching purely because time passes, with no file event.
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));
    let m = Monitor::start(rules, std::time::Duration::from_millis(50), std::time::Duration::from_millis(150), |_| {});
    wait_until("several timer-driven checks", || m.status().checks >= 4);
    m.stop();
}

#[test]
fn writes_to_the_hash_cache_next_to_rules_json_do_not_wake_the_monitor() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (watch, rules) = (root.join("W"), root.join("cfg").join("rules.json"));
    fs::create_dir_all(&watch).unwrap();
    write_rules(&rules, &watch, &root.join("X"));
    let m = Monitor::start(rules.clone(), std::time::Duration::from_millis(50), HOUR, |_| {});
    wait_until("first check", || m.status().checks >= 1);
    std::thread::sleep(std::time::Duration::from_millis(400));
    let before = m.status().checks;

    // A scan writing the hash cache (the same folder as rules.json).
    for i in 0..100 {
        fs::write(rules.parent().unwrap().join("cache.db"), vec![0u8; 100 + i]).unwrap();
        fs::write(rules.parent().unwrap().join("cache.db-wal"), vec![0u8; 50 + i]).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert_eq!(m.status().checks, before, "cache writes must not trigger re-checks");

    // ...but saving rules.json itself must.
    let mut r = rule("PDFs", &watch, &root.join("Y"));
    r.extensions = vec!["pdf".into()];
    save_rules(&rules, &RuleSet { rules: vec![r] }).unwrap();
    wait_until("a re-check after rules.json changed", || m.status().checks > before);
    m.stop();
}

// ---------- Windows hardening (cross-platform where possible) ----------

#[test]
fn the_walk_and_the_monitor_do_not_use_a_panicking_lock() {
    // a poisoned lock must never turn into a second panic inside the library code
    let src = |f: &str| std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(f)).unwrap();
    for f in ["walk.rs", "monitor.rs"] {
        let s = src(f);
        let prod = s.split("#[cfg(test)]").next().unwrap();
        assert!(!prod.contains(".lock().unwrap()"), "{f} still uses lock().unwrap() outside its tests");
    }
}

// ============================== An edited undo journal cannot aim a restore somewhere else ==============================
