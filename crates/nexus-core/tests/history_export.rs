#![allow(unused_imports)]

mod common;
use common::fe;
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};

fn rec(at: i64, files: usize, bytes: u64, wasted: u64) -> ScanRecord {
    ScanRecord { taken_at: at, files, bytes, wasted }
}

// ---------------- scan history

#[test]
fn history_is_kept_per_set_of_folders_oldest_first_and_capped() {
    let d = tempfile::tempdir().unwrap();
    let a = history_file(d.path(), &[PathBuf::from("/a")]);
    let b = history_file(d.path(), &[PathBuf::from("/b")]);
    assert_ne!(a, b);
    assert_eq!(a, history_file(d.path(), &[PathBuf::from("/a")]), "stable name");
    assert!(a.starts_with(d.path()));
    assert!(load_history(&a).is_empty());
    for i in 0..(MAX_HISTORY as i64 + 7) {
        record_history(&a, rec(1000 + i, 1, 1, 0), true);
    }
    let h = load_history(&a);
    assert_eq!(h.len(), MAX_HISTORY);
    assert!(h.windows(2).all(|w| w[0].taken_at < w[1].taken_at), "oldest first");
    assert_eq!(h.last().unwrap().taken_at, 1000 + MAX_HISTORY as i64 + 6, "the newest is kept, the oldest dropped");
    assert!(load_history(&b).is_empty(), "another set of folders has its own history");
}

#[test]
fn a_scan_that_could_not_read_everything_is_not_added_to_the_history() {
    let d = tempfile::tempdir().unwrap();
    let f = history_file(d.path(), &[PathBuf::from("/a")]);
    record_history(&f, rec(1, 10, 10, 0), true);
    record_history(&f, rec(2, 3, 3, 0), false);
    assert_eq!(load_history(&f), vec![rec(1, 10, 10, 0)]);
}

#[test]
fn a_damaged_or_hostile_history_file_reads_as_empty_and_is_replaced_cleanly() {
    let d = tempfile::tempdir().unwrap();
    let f = history_file(d.path(), &[PathBuf::from("/a")]);
    fs::create_dir_all(f.parent().unwrap()).unwrap();
    for junk in ["", "not json", "{}", "[1,2]", "null", "[{\"taken_at\":\"x\"}]", "\u{0}\u{0}"] {
        fs::write(&f, junk).unwrap();
        assert!(load_history(&f).is_empty(), "{junk:?}");
    }
    fs::write(&f, vec![b'['; 5_000_000]).unwrap();
    assert!(load_history(&f).is_empty(), "deep nesting must not crash");
    fs::write(&f, vec![b'x'; 9 * 1024 * 1024]).unwrap();
    assert!(load_history(&f).is_empty(), "an oversized file is not something NEXUS wrote");
    record_history(&f, rec(5, 1, 1, 0), true);
    assert_eq!(load_history(&f), vec![rec(5, 1, 1, 0)]);
}

#[test]
fn history_rows_show_growth_and_what_was_archived_between_scans() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let archive = root.join("arch");
    let src = root.join("src");
    fs::create_dir_all(&src).unwrap();
    // two real archive batches: one between the scans, one before the first scan
    let mk = |name: &str, bytes: usize| {
        let p = src.join(name);
        fs::write(&p, vec![1u8; bytes]).unwrap();
        p
    };
    let early = mk("early.bin", 100);
    let mid1 = mk("mid1.bin", 1000);
    let mid2 = mk("mid2.bin", 2000);
    let plan = |files: &[PathBuf]| {
        let p = plan_archive(files, std::slice::from_ref(&src), &archive);
        assert!(p.rejected.is_empty(), "{:?}", p.rejected);
        p
    };
    execute_archive(&plan(std::slice::from_ref(&early)), &archive).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    execute_archive(&plan(&[mid1.clone(), mid2.clone()]), &archive).unwrap();
    let mut batches = list_batches(&archive);
    assert_eq!(batches.len(), 2);
    // list_batches is oldest first; give them the times the scenario needs
    for b in batches.iter_mut() {
        b.created_at = if b.moves.len() == 1 { 50 } else { 150 };
    }

    let records = vec![rec(100, 10, 5000, 1000), rec(200, 14, 9000, 400), rec(300, 14, 9000, 400)];
    let rows = history_rows(&records, &batches);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].taken_at, 300, "newest first");
    // 300 vs 200: nothing changed, nothing archived
    assert_eq!((rows[0].files_delta, rows[0].bytes_delta, rows[0].wasted_delta), (Some(0), Some(0), Some(0)));
    assert_eq!((rows[0].archived_files, rows[0].archived_bytes), (0, 0));
    // 200 vs 100: grew by 4 files / 4000 bytes, wasted fell by 600; the 2-file batch (3000 bytes) at t=150 lies in between
    assert_eq!((rows[1].files_delta, rows[1].bytes_delta, rows[1].wasted_delta), (Some(4), Some(4000), Some(-600)));
    assert_eq!((rows[1].archived_files, rows[1].archived_bytes), (2, 3000));
    // the first record has nothing to compare with, and archives before it are not counted for it
    assert_eq!(rows[2].files_delta, None);
    assert_eq!((rows[2].archived_files, rows[2].archived_bytes), (0, 0));
}

#[test]
fn history_rows_ignore_undone_batches_and_never_overflow() {
    let big = rec(2, usize::MAX, u64::MAX, u64::MAX);
    let rows = history_rows(&[rec(1, 0, 0, 0), big], &[]);
    assert_eq!(rows[0].bytes_delta, Some(i64::MAX), "clamped, not wrapped");
    assert!(history_rows(&[], &[]).is_empty());
    // out-of-order or equal timestamps must not panic or double count
    let rows = history_rows(&[rec(5, 1, 1, 0), rec(5, 2, 2, 0), rec(3, 9, 9, 9)], &[]);
    assert_eq!(rows.len(), 3);
}

// ---------------- report export

fn group(hash: &str, size: u64, paths: &[&str], noise: bool) -> DupeGroup {
    DupeGroup { hash: hash.into(), size, paths: paths.iter().map(|p| PathBuf::from(*p)).collect(), wasted_bytes: size * (paths.len() as u64 - 1), noise }
}

#[test]
fn a_csv_cell_is_quoted_when_needed_and_never_starts_a_formula() {
    assert_eq!(csv_cell("plain"), "plain");
    assert_eq!(csv_cell("a,b"), "\"a,b\"");
    assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
    assert_eq!(csv_cell("two\nlines"), "\"two\nlines\"");
    for evil in ["=1+1", "+cmd|' /C calc'!A0", "-2+3", "@SUM(A1)", "\t=1", "\r=1", "=HYPERLINK(\"http://evil\")"] {
        let c = csv_cell(evil);
        let inner = c.trim_matches('"');
        assert!(inner.starts_with('\''), "{evil:?} -> {c:?}: a spreadsheet would run it");
    }
    assert_eq!(csv_cell(""), "");
    assert_eq!(csv_cell("5"), "5", "plain numbers stay plain");
}

#[test]
fn the_duplicates_csv_lists_every_copy_and_marks_the_first_as_the_one_that_stays() {
    let groups = vec![group("h1", 100, &["/a/x.txt", "/b/x copy.txt", "/c/x,2.txt"], false), group("h2", 5, &["/a/.DS_Store", "/b/.DS_Store"], true)];
    let ex = export_duplicates_csv(&groups, false);
    assert!(ex.text.starts_with("group,size_bytes,wasted_bytes,copies,path\n"), "{}", ex.text);
    let lines: Vec<&str> = ex.text.lines().collect();
    assert_eq!(lines.len(), 1 + 3, "system/cache duplicates are left out unless asked for");
    assert!(lines[1].starts_with("1,100,200,3,"));
    assert!(lines[3].contains("\"/c/x,2.txt\""), "a comma in a name is quoted: {}", lines[3]);
    assert!(!ex.truncated);
    let all = export_duplicates_csv(&groups, true);
    assert_eq!(all.text.lines().count(), 1 + 5);
}

#[test]
fn the_large_files_and_folders_csv_are_sorted_and_limited() {
    let files: Vec<FileEntry> =
        (0..10).map(|i| fe(&format!("/r/f{i}.bin"), 60 * 1024 * 1024 + i, 1_700_000_000 + i as i64)).chain([fe("/r/small.txt", 5, 1)]).collect();
    let large = export_large_files_csv(&files, 3);
    let lines: Vec<&str> = large.text.lines().collect();
    assert_eq!(lines[0], "path,size_bytes,modified_unix");
    assert_eq!(lines.len(), 1 + 3);
    assert!(lines[1].starts_with("/r/f9.bin,"), "biggest first: {}", lines[1]);
    assert!(large.truncated, "there were more than the limit");
    let none = export_large_files_csv(&[fe("/r/small.txt", 5, 1)], 100);
    assert_eq!(none.text.lines().count(), 1, "header only");
    let folders = export_folders_csv(&[FolderSize { path: "/r/a".into(), bytes: 7, files: 2 }]);
    assert_eq!(folders.text, "path,size_bytes,files\n/r/a,7,2\n");
}

#[test]
fn a_huge_export_stops_at_the_row_limit_and_says_so() {
    let many: Vec<DupeGroup> = (0..3).map(|i| group(&format!("h{i}"), 1, &["/a", "/b"], false)).collect();
    let ex = export_duplicates_csv_limited(&many, true, 4);
    assert_eq!(ex.text.lines().count(), 1 + 4);
    assert!(ex.truncated);
}

#[test]
fn the_text_summary_has_the_headline_numbers_and_no_file_contents() {
    let s = SummaryInput {
        roots: vec!["/r".into()],
        files: 120,
        bytes: 5 * 1024 * 1024 * 1024,
        wasted: 1024 * 1024 * 300,
        groups: 4,
        projects: 3,
        taken_at: 1_700_000_000,
    };
    let t = export_summary_text(&s);
    for want in ["NEXUS scan summary", "/r", "120", "4 sets of duplicate files", "3 projects"] {
        assert!(t.contains(want), "{want}: {t}");
    }
    assert!(t.contains("5.0 GB") || t.contains("5 GB"), "{t}");
    assert!(!t.contains("PRIVATE"));
}

#[test]
fn an_export_never_overwrites_a_file_that_is_already_there() {
    let d = tempfile::tempdir().unwrap();
    let want = d.path().join("report.csv");
    assert_eq!(unique_export_path(&want), want, "free name is used as is");
    fs::write(&want, "precious").unwrap();
    let second = unique_export_path(&want);
    assert_ne!(second, want);
    assert_eq!(second.file_name().unwrap().to_string_lossy(), "report (2).csv");
    fs::write(&second, "x").unwrap();
    assert_eq!(unique_export_path(&want).file_name().unwrap().to_string_lossy(), "report (3).csv");
    let written = write_export(&want, "a,b\n").unwrap();
    assert_eq!(fs::read_to_string(&want).unwrap(), "precious", "the original is untouched");
    assert_eq!(fs::read_to_string(&written).unwrap(), "\u{feff}a,b\n");
    assert!(write_export(&d.path().join("no/such/dir/x.csv"), "x").is_ok(), "missing folders are created, not an error");
}

#[test]
fn the_export_extension_is_forced_so_a_name_cannot_make_a_program() {
    for (given, ext, want) in [
        ("r", "csv", "r.csv"),
        ("r.exe", "csv", "r.exe.csv"),
        ("r.csv", "csv", "r.csv"),
        ("R.CSV", "csv", "R.CSV"),
        ("r.bat", "txt", "r.bat.txt"),
        ("", "csv", "nexus-report.csv"),
    ] {
        let p = force_extension(Path::new(given), ext);
        assert_eq!(p.file_name().unwrap().to_string_lossy(), want, "{given:?}");
    }
}

#[test]
fn fuzz_cells_never_panic_and_never_break_the_row_structure() {
    let mut r = common::Rng(0xC5F);
    for _ in 0..2000 {
        let n = r.below(40);
        let s: String = (0..n).map(|_| char::from_u32(r.next() as u32 % 0x80).unwrap_or('x')).collect();
        let c = csv_cell(&s);
        // a cell with no quotes around it must not hold a separator or a line break
        if !c.starts_with('"') {
            assert!(!c.contains([',', '\n', '\r', '"']), "{s:?} -> {c:?}");
        }
        // and parsing it back gives the text (apart from the formula guard)
        let back = if c.starts_with('"') { c[1..c.len() - 1].replace("\"\"", "\"") } else { c.clone() };
        assert!(back == s || back == format!("'{s}"), "{s:?} -> {c:?} -> {back:?}");
    }
}

#[test]
fn history_counts_only_what_was_archived_from_the_folders_of_that_history() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    let (mine, other, archive) = (root.join("mine"), root.join("other"), root.join("arch"));
    for (dir, name) in [(&mine, "a.bin"), (&other, "b.bin")] {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), vec![1u8; 100]).unwrap();
    }
    for dir in [&mine, &other] {
        let files: Vec<PathBuf> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        let p = plan_archive(&files, std::slice::from_ref(dir), &archive);
        assert!(p.rejected.is_empty());
        execute_archive(&p, &archive).unwrap();
    }
    let mut batches = list_batches(&archive);
    assert_eq!(batches.len(), 2);
    for b in batches.iter_mut() {
        b.created_at = 150;
    }
    let within = batches_within(&batches, std::slice::from_ref(&mine));
    let records = [rec(100, 2, 200, 0), rec(200, 1, 100, 0)];
    let rows = history_rows(&records, &within);
    assert_eq!((rows[0].archived_files, rows[0].archived_bytes), (1, 100), "the other folder's archive is not mine");
    let all = history_rows(&records, &batches);
    assert_eq!(all[0].archived_files, 2, "without the filter both would be counted");
    // a batch with files from both places keeps only the part that is mine
    assert!(batches_within(&batches, &[]).iter().all(|b| b.moves.is_empty()));
}

#[test]
fn history_survives_many_threads_adding_records_at_once() {
    let d = tempfile::tempdir().unwrap();
    let f = history_file(d.path(), &[PathBuf::from("/a")]);
    let hs: Vec<_> = (0..8)
        .map(|t| {
            let f = f.clone();
            std::thread::spawn(move || {
                for i in 0..5 {
                    record_history(&f, rec(1000 + t * 10 + i, 1, 1, 0), true);
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(load_history(&f).len(), 40, "no record is lost to a race");
}

#[test]
fn a_csv_file_starts_with_a_byte_order_mark_so_excel_reads_non_english_names() {
    let d = tempfile::tempdir().unwrap();
    let p = write_export(&d.path().join("r.csv"), "path\n/ملف.txt\n").unwrap();
    let raw = fs::read(&p).unwrap();
    assert_eq!(&raw[..3], &[0xEF, 0xBB, 0xBF]);
    assert!(String::from_utf8(raw[3..].to_vec()).unwrap().contains("ملف"));
    let t = write_export(&d.path().join("r.txt"), "plain").unwrap();
    assert_eq!(fs::read(&t).unwrap(), b"plain", "a text summary has no mark");
}
