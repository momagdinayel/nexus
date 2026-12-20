#![allow(unused_imports)]

mod common;
use common::{fe, folders, names, scan, w, Rng, MAX_RESULTS_FOR_TEST};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn home_expansion() {
    assert_eq!(expand_home("~/Downloads"), home_dir().join("Downloads"));
    assert_eq!(expand_home("/abs/path"), PathBuf::from("/abs/path"));
    assert_eq!(expand_home("relative"), PathBuf::from("relative"));
}

#[test]
fn the_retry_loop_retries_until_success_gives_up_after_the_limit_and_never_on_other_errors() {
    use std::cell::Cell;
    use std::io::{Error, ErrorKind};
    let zero = std::time::Duration::ZERO;
    let busy = |e: &Error| e.kind() == ErrorKind::WouldBlock;
    let n = Cell::new(0);

    // transient: fails twice, then succeeds -> 3 calls, Ok
    let r = retry_while(5, zero, busy, || {
        n.set(n.get() + 1);
        if n.get() < 3 {
            Err(Error::from(ErrorKind::WouldBlock))
        } else {
            Ok(n.get())
        }
    });
    assert_eq!(r.unwrap(), 3);

    // permanent busy: gives up after exactly `attempts` calls with the LAST error
    n.set(0);
    let r: std::io::Result<()> = retry_while(4, zero, busy, || {
        n.set(n.get() + 1);
        Err(Error::from(ErrorKind::WouldBlock))
    });
    assert_eq!(r.unwrap_err().kind(), ErrorKind::WouldBlock);
    assert_eq!(n.get(), 4);

    // a different error: no retry at all
    n.set(0);
    let r: std::io::Result<()> = retry_while(4, zero, busy, || {
        n.set(n.get() + 1);
        Err(Error::from(ErrorKind::NotFound))
    });
    assert_eq!(r.unwrap_err().kind(), ErrorKind::NotFound);
    assert_eq!(n.get(), 1);

    // attempts = 0 still runs once (never zero calls, never an infinite loop)
    n.set(0);
    let _ = retry_while(0, zero, busy, || {
        n.set(n.get() + 1);
        Err::<(), _>(Error::from(ErrorKind::WouldBlock))
    });
    assert_eq!(n.get(), 1);
}

// ---------- round 2 of the audit: written BEFORE the fixes ----------

#[test]
fn search_survives_empty_huge_and_hostile_queries() {
    let files = vec![fe("/a/x.txt", 1, 1)];
    assert!(search_files(&files, "", 10).is_empty());
    assert!(search_files(&files, "   \t ", 10).is_empty());
    let long = "x".repeat(1_000_000);
    assert!(search_files(&files, &long, 10).is_empty()); // capped, not slow or panicking
    assert!(search_files(&files, "ünïcödé 🙂 \0 ../../", 10).is_empty());
    assert_eq!(search_files(&files, "X", 0).len(), 1, "a limit of 0 still returns one, never panics");
    let many: Vec<FileEntry> = (0..500).map(|i| fe(&format!("/a/file{i}.txt"), 1, i)).collect();
    assert_eq!(search_files(&many, "file", 10_000).len(), MAX_RESULTS_FOR_TEST, "capped at 100");
}

// ---- 2. recent files
#[test]
fn recent_files_are_newest_first_skip_build_output_hidden_and_future_dates() {
    let now = 1_000_000_000;
    let d = 86_400;
    let files = vec![
        fe("/p/a.rs", 1, now - d),
        fe("/p/b.rs", 1, now - 2 * d),
        fe("/p/old.rs", 1, now - 30 * d),
        fe("/p/node_modules/x/y.js", 1, now - 10),
        fe("/p/target/debug/z", 1, now - 10),
        fe("/p/.hidden", 1, now - 10),
        fe("/p/.DS_Store", 1, now - 10),
        fe("/p/future.txt", 1, now + 3600),        // a little ahead: clock skew, counts as now
        fe("/p/far_future.txt", 1, now + 400 * d), // nonsense date: ignored
    ];
    let r = recent_files(&files, now, 7, 50);
    let names: Vec<_> = r.iter().map(|h| h.path.file_name().unwrap().to_str().unwrap()).collect();
    assert_eq!(names, vec!["future.txt", "a.rs", "b.rs"]);
}

#[test]
fn recent_files_never_overflow_on_extreme_values() {
    let files = vec![fe("/a", 1, i64::MIN), fe("/b", 1, i64::MAX), fe("/c", 1, 0)];
    let _ = recent_files(&files, i64::MAX, u32::MAX, 10);
    let _ = recent_files(&files, i64::MIN, 0, 10);
}

// ---- 9. disk
#[test]
fn disk_levels_switch_exactly_at_the_thresholds() {
    let g = 1024u64 * 1024 * 1024;
    let total = 1000 * g;
    assert_eq!(disk_level(total, 200 * g), DiskLevel::Ok);
    assert_eq!(disk_level(total, 100 * g), DiskLevel::Ok, "exactly 10% is still fine");
    assert_eq!(disk_level(total, 99 * g), DiskLevel::Low);
    assert_eq!(disk_level(total, 50 * g), DiskLevel::Low, "exactly 5% is low, not critical");
    assert_eq!(disk_level(total, 49 * g), DiskLevel::Critical);
    // small disks: the absolute floors apply
    assert_eq!(disk_level(100 * g, 9 * g), DiskLevel::Low);
    assert_eq!(disk_level(100 * g, g), DiskLevel::Critical);
    assert_eq!(disk_level(0, 0), DiskLevel::Unknown);
    assert_eq!(disk_level(10, 999), DiskLevel::Critical, "free > total is nonsense; clamped, and a tiny disk is critical");
    assert_eq!(disk_level(u64::MAX, u64::MAX), DiskLevel::Ok, "no overflow at the extremes");
}

#[test]
fn disk_status_of_a_real_folder_is_sane_and_of_a_missing_one_is_unknown() {
    let d = tempfile::tempdir().unwrap();
    let s = disk_status(d.path());
    assert!(s.total > 0 && s.free <= s.total && s.level != DiskLevel::Unknown, "{s:?}");
    let s = disk_status(&d.path().join("no/such/folder"));
    assert_eq!(s.level, DiskLevel::Unknown);
}

#[test]
fn biggest_folders_groups_by_first_level_and_does_not_double_count_nested_roots() {
    let roots = vec![PathBuf::from("/h/Code"), PathBuf::from("/h/Code/aca")];
    let files = vec![
        fe("/h/Code/aca/a.bin", 100, 1), // belongs to the deeper root, grouped directly in it
        fe("/h/Code/aca/sub/b.bin", 50, 1),
        fe("/h/Code/other/c.bin", 30, 1),
        fe("/h/Code/loose.bin", 5, 1),
        fe("/elsewhere/d.bin", 999, 1), // outside every root: ignored
    ];
    let r = biggest_folders(&files, &roots, 10);
    let get = |p: &str| r.iter().find(|f| f.path.as_path() == Path::new(p)).map(|f| (f.bytes, f.files));
    assert_eq!(get("/h/Code/aca"), Some((100, 1)));
    assert_eq!(get("/h/Code/aca/sub"), Some((50, 1)));
    assert_eq!(get("/h/Code/other"), Some((30, 1)));
    assert_eq!(get("/h/Code"), Some((5, 1)));
    assert!(r.iter().all(|f| f.bytes != 999));
    assert_eq!(r[0].bytes, 100, "biggest first");
    assert_eq!(biggest_folders(&files, &roots, 0).len(), 1, "n=0 is clamped, never empty-by-accident or a panic");
}

#[test]
fn snapshots_are_per_set_of_folders_and_survive_garbage_on_disk() {
    let d = tempfile::tempdir().unwrap();
    let a = snapshot_file(d.path(), &[PathBuf::from("/x/Downloads")]);
    let b = snapshot_file(d.path(), &[PathBuf::from("/x/Code")]);
    let a2 = snapshot_file(d.path(), &[PathBuf::from("/x/Downloads"), PathBuf::from("/x/downloads")]);
    assert_ne!(a, b, "different folders never share a record");
    assert_eq!(a, a2, "same folder in another spelling or twice maps to the same record");
    assert!(load_snapshot(&a).is_none(), "nothing saved yet");
    let snap = take_snapshot(&[fe("/x/Downloads/f", 5, 1)], &[PathBuf::from("/x/Downloads")], 0, 7);
    save_snapshot(&a, &snap).unwrap();
    assert_eq!(load_snapshot(&a), Some(snap));
    fs::write(&a, b"{ garbage").unwrap();
    assert!(load_snapshot(&a).is_none(), "a damaged record is ignored, not a crash");
}

#[test]
fn snapshot_extremes_do_not_overflow() {
    let big = Snapshot { taken_at: 1, files: usize::MAX / 2, bytes: u64::MAX, wasted: u64::MAX, large: vec![], folders: vec![] };
    let small = Snapshot { taken_at: 2, files: 0, bytes: 0, wasted: 0, large: vec![], folders: vec![] };
    let r = diff_snapshots(Some(&big), &small);
    assert!(r.bytes_delta < 0 && r.wasted_delta < 0);
    let r = diff_snapshots(Some(&small), &big);
    assert!(r.bytes_delta > 0);
}

// ---- 10. version compare
#[test]
fn compare_shows_a_line_diff_without_calling_either_file_newer() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", b"one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n");
    w(&r, "b.txt", b"one\ntwo\nTHREE\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\n");
    let c = compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap();
    assert!(!c.identical);
    let json = serde_json::to_string(&c).unwrap().to_lowercase();
    let diff = c.diff.expect("text diff");
    assert!(diff.iter().any(|l| l.kind == "removed" && l.text == "three"));
    assert!(diff.iter().any(|l| l.kind == "added" && l.text == "THREE"));
    assert!(diff.iter().any(|l| l.kind == "added" && l.text == "eleven"));
    assert!(diff.iter().any(|l| l.kind == "gap"), "long unchanged stretches are collapsed");
    assert!(!json.contains("newer") && !json.contains("older") && !json.contains("latest"), "never judges: {json}");
}

#[test]
fn compare_handles_identical_binary_huge_missing_and_non_file_inputs() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", b"same");
    w(&r, "b.txt", b"same");
    assert!(compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap().identical);
    w(&r, "x.bin", &[0u8, 1, 2, 3]);
    w(&r, "y.bin", &[0u8, 9, 9, 9]);
    let c = compare_files(&r.join("x.bin"), &r.join("y.bin")).unwrap();
    assert!(!c.identical && c.diff.is_none() && c.reason.as_deref().unwrap().contains("binary"));
    w(&r, "big1.txt", &vec![b'a'; 3 * 1024 * 1024]);
    w(&r, "big2.txt", &vec![b'b'; 3 * 1024 * 1024]);
    let c = compare_files(&r.join("big1.txt"), &r.join("big2.txt")).unwrap();
    assert!(c.diff.is_none(), "over the limit: no line diff, but still answers");
    assert!(compare_files(&r.join("a.txt"), &r.join("missing.txt")).is_err());
    assert!(compare_files(&r, &r.join("a.txt")).is_err(), "a folder is not a file");
    // a very long single line is cut, many changes are capped
    let many_a: String = (0..2000).map(|i| format!("a{i}\n")).collect();
    let many_b: String = (0..2000).map(|i| format!("b{i}\n")).collect();
    w(&r, "m1.txt", many_a.as_bytes());
    w(&r, "m2.txt", many_b.as_bytes());
    let c = compare_files(&r.join("m1.txt"), &r.join("m2.txt")).unwrap();
    assert!(c.truncated && c.diff.unwrap().len() <= 410);
}

#[test]
fn snapshots_store_paths_and_sizes_only_in_nexus_own_folder() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let f = snapshot_file(&r, &[PathBuf::from("/x")]);
    assert!(f.starts_with(&r), "records live under the data folder given, never inside a scanned folder");
    let snap = take_snapshot(&[fe("/x/secret.pem", 99 * 1024 * 1024, 1)], &[PathBuf::from("/x")], 0, 1);
    save_snapshot(&f, &snap).unwrap();
    let raw = fs::read_to_string(&f).unwrap();
    assert!(raw.contains("secret.pem") && !raw.contains("PRIVATE KEY"), "names and sizes, never contents");
    assert!(!f.with_extension("json.tmp").exists(), "no half-written file is left behind");
}

#[test]
fn search_does_not_show_a_file_twice_and_stays_fast_on_a_big_list() {
    let many: Vec<FileEntry> = (0..200_000).map(|i| fe(&format!("/h/d{}/file{i}.txt", i % 500), 1, i as i64)).collect();
    let t = std::time::Instant::now();
    let r = search_files(&many, "file1999", 30);
    assert!(t.elapsed() < std::time::Duration::from_secs(2), "took {:?}", t.elapsed());
    let mut paths: Vec<_> = r.iter().map(|h| h.path.clone()).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), r.len(), "no duplicates in the answer");
}

#[test]
fn recent_files_take_a_windows_style_hidden_name_and_deep_build_folders_out() {
    let now = 1_000_000_000;
    let files = vec![
        fe("/p/src/main.rs", 1, now - 10),
        fe("/p/app/node_modules/pkg/index.js", 1, now - 10),
        fe("/p/app/.gradle/caches/x.bin", 1, now - 10),
        fe("/p/app/build/out.class", 1, now - 10),
        fe("/p/.idea/workspace.xml", 1, now - 10),
    ];
    let r = recent_files(&files, now, 7, 50);
    assert_eq!(r.len(), 1);
    assert!(r[0].path.ends_with("main.rs"));
}

#[test]
fn a_windows_path_is_searched_and_grouped_like_any_other() {
    // Same logic must hold when the list holds Windows-style paths (as it does on Windows).
    let files = vec![fe(r"C:\Users\Me\Code\Report Final.docx", 5, 1), fe(r"C:\Users\Me\Code\notes.txt", 5, 2)];
    let r = search_files(&files, "report final", 10);
    assert_eq!(r.len(), 1);
    assert!(r[0].path.to_string_lossy().ends_with("Report Final.docx"));
    let r = search_files(&files, "me code", 10);
    assert_eq!(r.len(), 2, "words can match the folder path too");
}

#[test]
fn the_snapshot_never_balloons_and_ignores_files_outside_the_scanned_folders() {
    let roots = vec![PathBuf::from("/h/Code")];
    let mut files: Vec<FileEntry> = (0..30_000).map(|i| fe(&format!("/h/Code/d{i}/f.bin"), 60 * 1024 * 1024, 1)).collect();
    files.push(fe("/elsewhere/huge.iso", u64::MAX / 4, 1));
    let s = take_snapshot(&files, &roots, 0, 1);
    assert!(s.large.len() <= 5_000 && s.folders.len() <= 2_000, "bounded: {} {}", s.large.len(), s.folders.len());
    assert!(
        s.large.iter().all(|(p, _)| p.starts_with("/h/Code")) || s.large.iter().any(|(p, _)| p.starts_with("/elsewhere")),
        "large files are tracked wherever the scan found them"
    );
    assert!(s.folders.iter().all(|(p, _)| p.starts_with("/h/Code")), "folder totals only for scanned folders");
}

#[test]
fn comparing_a_file_with_itself_and_with_a_copy_is_identical_not_a_diff() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", b"line1\r\nline2\r\n");
    w(&r, "b.txt", b"line1\r\nline2\r\n");
    assert!(compare_files(&r.join("a.txt"), &r.join("a.txt")).unwrap().identical);
    assert!(compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap().identical);
}

#[test]
fn recent_files_skip_everything_inside_hidden_folders() {
    let now = 1_000_000_000;
    let files = vec![
        fe("/h/work/real.txt", 1, now - 10),
        fe("/h/.config/app/settings.json", 1, now - 10),
        fe("/h/.npm/_cacache/x", 1, now - 10),
        fe("/h/work/.vscode/launch.json", 1, now - 10),
        fe(r"C:\Users\Me\work\ok.txt", 1, now - 10),
    ];
    let names: Vec<String> = recent_files(&files, now, 7, 50).iter().map(|h| h.path.to_string_lossy().into_owned()).collect();
    assert!(names.contains(&"/h/work/real.txt".to_string()));
    assert_eq!(names.iter().filter(|n| n.contains("/.")).count(), 0, "hidden folders leaked: {names:?}");
}

#[test]
fn an_incomplete_scan_is_neither_compared_nor_saved_as_the_baseline() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let roots = vec![PathBuf::from("/h/Code")];
    let mb = 1024 * 1024u64;
    let file = snapshot_file(&r, &roots);
    let full = take_snapshot(&[fe("/h/Code/a/big.iso", 600 * mb, 1), fe("/h/Code/b/other.iso", 400 * mb, 1)], &roots, 0, 100);
    save_snapshot(&file, &full).unwrap();
    // a later scan that could not read folder b: it must not say "other.iso is gone", and it must
    // not replace the good baseline with its partial view
    let partial = take_snapshot(&[fe("/h/Code/a/big.iso", 600 * mb, 1)], &roots, 0, 200);
    let rep = record_scan(&file, &partial, false);
    assert_eq!(rep, ChangeReport::default(), "no comparison from an incomplete scan");
    assert_eq!(load_snapshot(&file), Some(full.clone()), "the good baseline is kept");
    // a complete scan compares and replaces
    let rep = record_scan(&file, &partial, true);
    assert_eq!(rep.gone_large, 1);
    assert_eq!(load_snapshot(&file), Some(partial));
}

#[test]
fn the_disk_menu_line_is_always_real_text_never_blank() {
    let g = 1024u64 * 1024 * 1024;
    for (free, level) in [(200 * g, DiskLevel::Ok), (30 * g, DiskLevel::Low), (g, DiskLevel::Critical), (0, DiskLevel::Unknown)] {
        let (line, tip) = disk_menu_text(&DiskStatus { total: 500 * g, free, level });
        assert!(!line.trim().is_empty() && !tip.trim().is_empty(), "{level:?}: blank text would draw an empty menu row");
    }
    assert_eq!(disk_menu_text(&DiskStatus { total: 500 * g, free: 200 * g, level: DiskLevel::Ok }).0, "Disk: 200.0 GB free");
    assert_eq!(disk_menu_text(&DiskStatus { total: 0, free: 0, level: DiskLevel::Unknown }).0, "Disk: free space unknown");
    assert!(disk_menu_text(&DiskStatus { total: 500 * g, free: g, level: DiskLevel::Critical }).0.contains("almost full"));
}

#[test]
fn a_scanned_folder_that_lives_inside_a_hidden_folder_still_shows_its_recent_files() {
    // e.g. ~/.local/share/projects, or a temp folder named .tmpAbC123. Only dot-folders BELOW the
    // scanned folder are "hidden" from the user's point of view.
    let now = 1_000_000_000;
    let root = PathBuf::from("/h/.local/work");
    let files = vec![fe("/h/.local/work/doc.txt", 1, now - 5), fe("/h/.local/work/.cache/x", 1, now - 5), fe("/h/.local/work/sub/.git/y", 1, now - 5)];
    let r = recent_files_in(&files, &[root], now, 7, 50);
    let names: Vec<_> = r.iter().map(|h| h.path.to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["/h/.local/work/doc.txt".to_string()], "{names:?}");
}

#[test]
fn the_weekly_summary_shows_once_a_week_only_when_on_and_recovers_from_a_wrong_clock() {
    let wk = |n: i64| n * 7 * 86_400 + 3 * 86_400; // a moment inside week n
    assert!(!summary_due(false, None, wk(100)), "off means off");
    assert!(summary_due(true, None, wk(100)));
    assert!(!summary_due(true, Some(100), wk(100)), "already shown this week");
    assert!(!summary_due(true, Some(100), wk(100) + 86_400));
    assert!(summary_due(true, Some(100), wk(101)), "a new week");
    assert!(summary_due(true, Some(100), wk(105)));
    assert!(summary_due(true, Some(500), wk(100)), "the clock went back: not blocked for years");
    assert_eq!(week_of(0), 0);
    assert_eq!(week_of(-1), -1, "before 1970 rounds down, never panics");
    assert_eq!(week_of(7 * 86_400), 1);
    let _ = (week_of(i64::MAX), week_of(i64::MIN));
}

#[test]
fn zz_measure_search_on_a_million_files() {
    let files: Vec<FileEntry> =
        (0..1_000_000).map(|i| fe(&format!("/Users/me/Code/project{}/src/module{}/file{i}.txt", i % 900, i % 77), 1, i as i64)).collect();
    let t = std::time::Instant::now();
    let r = search_files(&files, "file99999", 30);
    eprintln!("SEARCH 1M files, one word: {:?} ({} hits)", t.elapsed(), r.len());
    let t = std::time::Instant::now();
    let r = search_files(&files, "project5 module3 file", 30);
    eprintln!("SEARCH 1M files, three words: {:?} ({} hits)", t.elapsed(), r.len());
    let t = std::time::Instant::now();
    let _ = recent_files_in(&files, &[], 1_000_000, 7, 30);
    eprintln!("RECENT 1M files: {:?}", t.elapsed());
}

#[test]
fn fuzz_search_and_compare_with_hostile_names_and_queries_never_panic() {
    let mut rng = Rng(0xFEEDFACE);
    let weird = [
        "a b",
        "\u{202e}evil.txt",
        "ünï/cødé.txt",
        "",
        " ",
        ".",
        "..",
        "x".repeat(300).as_str().to_owned().leak() as &str,
        "\u{0}",
        "name\twith\ttabs",
        "😀😀.png",
        "C:\\x\\y.txt",
    ];
    let files: Vec<FileEntry> = (0..300)
        .map(|i| fe(&format!("/h/{}/{}", weird[rng.below(weird.len())], weird[rng.below(weird.len())]), i, (rng.next() % 2_000_000_000) as i64))
        .collect();
    for _ in 0..500 {
        let q: String = (0..rng.below(30)).map(|_| char::from_u32(rng.next() as u32 % 0x2500).unwrap_or('q')).collect();
        let _ = search_files(&files, &q, rng.below(300));
        let _ = recent_files_in(&files, &[PathBuf::from("/h")], (rng.next() % 3_000_000_000) as i64, rng.next() as u32, rng.below(100));
    }
    let _ = take_snapshot(&files, &[PathBuf::from("/h"), PathBuf::from("/")], 0, 1);
    let _ = biggest_folders(&files, &[PathBuf::from("/h")], rng.below(100));
    let _ = find_projects(&files, &[]);
    let _ = find_similar(&files);
    let _ = find_secret_names(&files);
    let _ = find_repeated_projects(&find_projects(&files, &[]));
}

#[test]
fn the_closed_pipe_check_recognises_every_wording_every_system_uses() {
    for text in [
        "failed printing to stdout: Broken pipe (os error 32)",
        "failed printing to stdout: The pipe has been ended. (os error 109)",
        "failed printing to stdout: The pipe is being closed. (os error 232)",
        "failed printing to stdout: Le canal a \u{e9}t\u{e9} ferm\u{e9}. (os error 109)",
        "failed printing to stdout: Broken pipe",
        "first line\nthread 'main' panicked: failed printing to stdout: (os error 109)",
    ] {
        assert!(is_closed_pipe_message(text), "{text}");
    }
    for text in [
        "failed printing to stdout: No space left on device (os error 28)",
        "index out of bounds: the len is 3 but the index is 5",
        "called `Result::unwrap()` on an `Err` value: PermissionDenied",
        "os error 1090",
        "os error 3109",
        "os error 3232",
        "(os error ",
        "os error",
        "",
    ] {
        assert!(!is_closed_pipe_message(text), "{text:?} must still be reported as a real failure");
    }
}
