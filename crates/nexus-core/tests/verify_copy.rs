#![allow(unused_imports)]

mod common;
use common::{names, proj, scan, w};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ======================================================================= verify a copy

fn two(files_a: &[(&str, &[u8])], files_b: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    let (a, b) = (r.join("original"), r.join("copy"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    for (n, c) in files_a {
        w(&a, n, c);
    }
    for (n, c) in files_b {
        w(&b, n, c);
    }
    (d, a, b)
}
fn run(a: &Path, b: &Path) -> VerifyReport {
    verify_copy(a, b, &Arc::new(ScanControl::new())).unwrap()
}
fn paths(v: &[Difference]) -> Vec<&str> {
    v.iter().map(|d| d.path.as_str()).collect()
}

#[test]
fn an_exact_copy_is_identical_and_says_how_many_files_matched() {
    let (_d, a, b) = two(
        &[("x.txt", b"one"), ("sub/y.txt", b"two"), ("sub/deep/z.bin", &[0u8, 1, 2])],
        &[("x.txt", b"one"), ("sub/y.txt", b"two"), ("sub/deep/z.bin", &[0u8, 1, 2])],
    );
    let r = run(&a, &b);
    assert!(r.identical && !r.incomplete, "{r:?}");
    assert_eq!((r.same, r.files_in_original, r.files_in_copy), (3, 3, 3));
    assert!(verify_headline(&r).contains("all 3 files are identical"));
}

#[test]
fn missing_different_and_extra_files_are_each_named_by_their_relative_path() {
    let (_d, a, b) = two(
        &[("keep.txt", b"same"), ("gone.txt", b"lost"), ("sub/edited.txt", b"before"), ("sizes.txt", b"short")],
        &[("keep.txt", b"same"), ("sub/edited.txt", b"after!"), ("sizes.txt", b"much longer now"), ("new/only_here.txt", b"x")],
    );
    let r = run(&a, &b);
    assert_eq!(paths(&r.missing), vec!["gone.txt"]);
    assert_eq!(paths(&r.different), vec!["sizes.txt", "sub/edited.txt"]);
    assert_eq!(paths(&r.extra), vec!["new/only_here.txt"]);
    assert_eq!(r.same, 1);
    assert!(!r.identical);
    let h = verify_headline(&r);
    assert!(h.contains("1 missing") && h.contains("2 different") && h.contains("1 only in the copy"), "{h}");
}

#[test]
fn same_size_but_different_bytes_is_caught_not_assumed_equal() {
    // A name-and-size comparison would call these equal. Only the content says otherwise.
    let (_d, a, b) = two(&[("data.bin", b"AAAAAAAAAA")], &[("data.bin", b"AAAAAAAAAB")]);
    let r = run(&a, &b);
    assert_eq!(paths(&r.different), vec!["data.bin"]);
    assert!(r.different[0].detail.contains("same size"), "{:?}", r.different);
}

#[test]
fn a_change_in_the_very_last_byte_of_a_large_file_is_caught() {
    let (_d, a, b) = two(&[], &[]);
    let mut big = vec![7u8; 3 * 1024 * 1024 + 11];
    fs::write(a.join("big.bin"), &big).unwrap();
    *big.last_mut().unwrap() ^= 1;
    fs::write(b.join("big.bin"), &big).unwrap();
    assert_eq!(paths(&run(&a, &b).different), vec!["big.bin"]);
}

#[test]
fn empty_files_and_empty_folders_do_not_confuse_it() {
    let (_d, a, b) = two(&[("empty.txt", b""), ("e2.txt", b"")], &[("empty.txt", b""), ("e2.txt", b"x")]);
    fs::create_dir_all(a.join("emptydir")).unwrap();
    let r = run(&a, &b);
    assert_eq!(r.same, 1);
    assert_eq!(paths(&r.different), vec!["e2.txt"]);
}

#[test]
fn files_inside_node_modules_and_hidden_folders_are_compared_too() {
    // A normal scan skips these. A backup that silently dropped them is exactly what this reveals.
    let (_d, a, b) = two(&[("proj/node_modules/lib/i.js", b"1"), ("proj/.config/s.json", b"2"), ("proj/.git/HEAD", b"ref")], &[("proj/.config/s.json", b"2")]);
    let r = run(&a, &b);
    assert_eq!(paths(&r.missing), vec!["proj/.git/HEAD", "proj/node_modules/lib/i.js"]);
    assert_eq!(r.same, 1);
}

#[test]
fn operating_system_litter_is_ignored_on_both_sides() {
    let (_d, a, b) = two(&[("a.txt", b"1"), (".DS_Store", b"x"), ("Thumbs.db", b"x")], &[("a.txt", b"1"), ("._a.txt", b"x"), ("desktop.ini", b"x")]);
    let r = run(&a, &b);
    assert!(r.identical, "{r:?}");
    assert_eq!((r.files_in_original, r.files_in_copy), (1, 1));
}

#[test]
fn a_copy_on_a_case_insensitive_drive_pairs_up_names_that_differ_only_in_case() {
    let (_d, a, b) = two(&[("Report.TXT", b"same"), ("dir/File.md", b"same")], &[("report.txt", b"same"), ("DIR/file.md", b"same")]);
    let r = run(&a, &b);
    assert!(r.identical, "{r:?}");
}

#[test]
fn names_that_clash_by_case_are_not_folded_together_when_the_system_can_tell_them_apart() {
    // Only meaningful where a folder can hold both; skipped on case-insensitive systems.
    let d = tempfile::tempdir().unwrap();
    let r0 = canonicalize(d.path()).unwrap();
    let (a, b) = (r0.join("o"), r0.join("c"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(a.join("x.txt"), b"lower").unwrap();
    fs::write(a.join("X.txt"), b"upper").unwrap();
    if fs::read_dir(&a).unwrap().count() < 2 {
        return;
    }
    fs::write(b.join("x.txt"), b"lower").unwrap();
    fs::write(b.join("X.txt"), b"upper").unwrap();
    assert!(run(&a, &b).identical);
    fs::write(b.join("X.txt"), b"CHANGED").unwrap();
    assert_eq!(paths(&run(&a, &b).different), vec!["X.txt"]);
}

#[test]
fn unicode_and_awkward_names_compare_correctly() {
    let names = ["é.txt", "日本語/ファイル.txt", "with space.txt", "emoji \u{1F600}.txt", "  lead.txt"];
    let content: Vec<(&str, &[u8])> = names.iter().map(|n| (*n, b"same" as &[u8])).collect();
    let (_d, a, b) = two(&content, &content);
    let r = run(&a, &b);
    assert!(r.identical, "{r:?}");
    assert_eq!(r.same, names.len());
}

#[test]
fn the_same_folder_or_nested_folders_are_refused_with_a_clear_message() {
    let (_d, a, _b) = two(&[("a.txt", b"1")], &[]);
    let e = verify_copy(&a, &a, &Arc::new(ScanControl::new())).unwrap_err();
    assert!(e.contains("same folder"), "{e}");
    fs::create_dir_all(a.join("inner")).unwrap();
    let e = verify_copy(&a, &a.join("inner"), &Arc::new(ScanControl::new())).unwrap_err();
    assert!(e.contains("inside the other"), "{e}");
    let e = verify_copy(&a.join("inner"), &a, &Arc::new(ScanControl::new())).unwrap_err();
    assert!(e.contains("inside the other"), "{e}");
}

#[test]
fn a_missing_folder_or_a_file_instead_of_a_folder_is_an_error_not_a_crash() {
    let (_d, a, b) = two(&[("a.txt", b"1")], &[]);
    assert!(verify_copy(&a, &a.join("nope"), &Arc::new(ScanControl::new())).is_err());
    assert!(verify_copy(&a.join("a.txt"), &b, &Arc::new(ScanControl::new())).unwrap_err().contains("Not a folder"));
    assert!(verify_copy(Path::new(""), &b, &Arc::new(ScanControl::new())).is_err());
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_is_unchecked_never_called_missing_or_same_and_makes_the_answer_incomplete() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, a, b) = two(&[("ok.txt", b"1"), ("locked.txt", b"secret")], &[("ok.txt", b"1"), ("locked.txt", b"secret")]);
    fs::set_permissions(b.join("locked.txt"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(b.join("locked.txt")).is_ok() {
        return;
    } // running as root: nothing is unreadable
    let r = run(&a, &b);
    fs::set_permissions(b.join("locked.txt"), fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(paths(&r.unchecked), vec!["locked.txt"]);
    assert!(r.missing.is_empty() && r.different.is_empty());
    assert!(r.incomplete && !r.identical, "an unchecked file must never read as 'identical'");
    assert!(verify_headline(&r).contains("could not be checked"));
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_listed_makes_the_answer_incomplete_not_complete() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, a, b) = two(&[("ok.txt", b"1"), ("locked/inner.txt", b"2")], &[("ok.txt", b"1"), ("locked/inner.txt", b"2")]);
    fs::set_permissions(b.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(b.join("locked")).is_ok() {
        return;
    }
    let r = run(&a, &b);
    fs::set_permissions(b.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!r.unreadable_folders.is_empty(), "{r:?}");
    assert!(r.incomplete && !r.identical, "an unreadable folder must never read as 'identical': {r:?}");
    assert!(verify_headline(&r).contains("may be incomplete"));
}

#[cfg(unix)]
#[test]
fn symbolic_links_are_not_followed_out_of_the_folder() {
    let d = tempfile::tempdir().unwrap();
    let r0 = canonicalize(d.path()).unwrap();
    let (a, b, outside) = (r0.join("o"), r0.join("c"), r0.join("outside"));
    for p in [&a, &b, &outside] {
        fs::create_dir_all(p).unwrap();
    }
    w(&outside, "secret.txt", b"not part of either folder");
    w(&a, "real.txt", b"1");
    w(&b, "real.txt", b"1");
    std::os::unix::fs::symlink(&outside, a.join("link_to_outside")).unwrap();
    let r = run(&a, &b);
    assert!(r.identical, "a link must not pull outside files into the comparison: {r:?}");
    assert_eq!(r.files_in_original, 1);
}

#[test]
fn it_never_changes_either_folder() {
    let (_d, a, b) = two(&[("a.txt", b"1"), ("only_a.txt", b"x")], &[("a.txt", b"2"), ("only_b.txt", b"y")]);
    let snap = |p: &Path| {
        let mut v: Vec<(String, Vec<u8>)> = Vec::new();
        for e in fs::read_dir(p).unwrap().flatten() {
            v.push((e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap()));
        }
        v.sort();
        v
    };
    let (sa, sb) = (snap(&a), snap(&b));
    let _ = run(&a, &b);
    assert_eq!((snap(&a), snap(&b)), (sa, sb));
}

#[test]
fn cancelling_stops_it_and_is_reported_as_cancelled() {
    let (_d, a, b) = two(&[("a.txt", b"1")], &[("a.txt", b"1")]);
    let ctl = Arc::new(ScanControl::new());
    ctl.cancel();
    assert_eq!(verify_copy(&a, &b, &ctl).unwrap_err(), "cancelled");
}

#[test]
fn each_list_is_capped_and_the_answer_says_it_was_cut_short() {
    let d = tempfile::tempdir().unwrap();
    let r0 = canonicalize(d.path()).unwrap();
    let (a, b) = (r0.join("o"), r0.join("c"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    for i in 0..(MAX_LISTED + 50) {
        fs::write(a.join(format!("f{i}.txt")), b"x").unwrap();
    }
    let r = run(&a, &b);
    assert_eq!(r.missing.len(), MAX_LISTED);
    assert!(r.truncated && !r.identical);
    assert!(verify_headline(&r).contains(&format!("{}+ missing", MAX_LISTED)), "{}", verify_headline(&r));
}

#[test]
fn a_file_whose_size_differs_is_not_read_at_all() {
    // Different size already proves different content, so reading either file would only waste
    // time on a slow USB drive or network share. The progress counter counts bytes actually read.
    let d = tempfile::tempdir().unwrap();
    let r0 = canonicalize(d.path()).unwrap();
    let (a, b) = (r0.join("o"), r0.join("c"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(a.join("big.bin"), vec![1u8; 5_000_000]).unwrap();
    fs::write(b.join("big.bin"), vec![1u8; 4_999_999]).unwrap();
    let ctl = Arc::new(ScanControl::new());
    let r = verify_copy(&a, &b, &ctl).unwrap();
    assert_eq!(paths(&r.different), vec!["big.bin"]);
    assert_eq!(ctl.snapshot().bytes_done, 0, "bytes were read for a pair that cannot match");
}

#[test]
fn a_copy_with_only_extra_files_is_reported_as_extra_and_not_as_identical() {
    // Everything from the original is present and correct; the copy just holds more. That is a
    // different folder (a backup that has grown, or the wrong folder), so it must not read "identical".
    let (_d, a, b) = two(&[("a.txt", b"1")], &[("a.txt", b"1"), ("surprise.txt", b"2")]);
    let r = run(&a, &b);
    assert_eq!(paths(&r.extra), vec!["surprise.txt"]);
    assert!(r.missing.is_empty() && r.different.is_empty() && r.unchecked.is_empty());
    assert!(!r.identical, "extra files in the copy must prevent 'identical': {r:?}");
    assert!(verify_headline(&r).contains("1 only in the copy"), "{}", verify_headline(&r));
}

#[test]
fn a_cancel_during_the_comparison_stops_it_without_reading_everything() {
    // (The per-file check and the per-MiB check inside hashing both stop it; either alone is enough.)
    // The walk finishes, then the comparison starts: cancel from a thread the moment hashing
    // begins (the phase changes to HashingFull) and the run must stop, not read all 300 files.
    let d = tempfile::tempdir().unwrap();
    let r0 = canonicalize(d.path()).unwrap();
    let (a, b) = (r0.join("o"), r0.join("c"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    for i in 0..300 {
        for p in [&a, &b] {
            fs::write(p.join(format!("f{i:03}.bin")), vec![9u8; 400_000]).unwrap();
        }
    }
    let ctl = Arc::new(ScanControl::new());
    let c = ctl.clone();
    let t = std::thread::spawn(move || loop {
        let p = c.snapshot();
        if p.phase == Phase::HashingFull && p.bytes_done > 0 {
            c.cancel();
            return;
        }
        if p.phase == Phase::Done {
            return;
        }
        std::thread::yield_now();
    });
    let res = verify_copy(&a, &b, &ctl);
    let _ = t.join();
    assert_eq!(res.unwrap_err(), "cancelled");
    assert!(ctl.snapshot().bytes_done < 300 * 2 * 400_000, "the whole comparison was read even though it was cancelled");
}

#[test]
fn the_result_is_the_same_whichever_order_the_folders_were_walked_in() {
    let (_d, a, b) = two(&[("z.txt", b"1"), ("a.txt", b"2"), ("m/n.txt", b"3")], &[("a.txt", b"X"), ("q.txt", b"4")]);
    let r1 = run(&a, &b);
    let r2 = run(&a, &b);
    assert_eq!(r1, r2);
    assert_eq!(paths(&r1.missing), vec!["m/n.txt", "z.txt"]);
}
