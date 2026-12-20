#![allow(unused_imports)]

mod common;
use common::{fe, folders, make_symlink, names, rule, scan, scan_files, setup_archive, w};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn excluded_dirs_and_symlinks_are_not_followed() {
    let d = tempfile::tempdir().unwrap();
    w(d.path(), "node_modules/pkg/x.js", b"dep");
    w(d.path(), "real/file.txt", b"hello");
    let outside = tempfile::tempdir().unwrap();
    w(outside.path(), "secret_elsewhere.txt", b"outside");
    let _ = make_symlink(outside.path(), &d.path().join("link"));
    let r = scan(d.path());
    let has = |f: &dyn Fn(&Path) -> bool| r.files.iter().any(|e| f(&e.path));
    assert!(has(&|p| p.ends_with(Path::new("real").join("file.txt"))));
    assert!(!has(&|p| p.components().any(|c| c.as_os_str() == "node_modules")));
    assert!(!has(&|p| p.to_string_lossy().contains("secret_elsewhere")));
}

#[test]
fn files_outside_chosen_folders_and_symlinks_are_rejected() {
    let (d, root, archive) = setup_archive();
    w(&root, "ok.txt", b"ok");
    let outside = canonicalize(d.path()).unwrap().join("elsewhere.txt");
    fs::write(&outside, b"nope").unwrap();
    // Creating symlinks needs a privilege on Windows; if it is refused, skip only that part.
    let made_symlink = make_symlink(&root.join("ok.txt"), &root.join("link.txt"));

    let plan =
        plan_archive(&[outside.clone(), root.join("link.txt"), root.join("ok.txt"), PathBuf::from("relative.txt")], std::slice::from_ref(&root), &archive);
    assert_eq!(plan.moves.len(), 1);
    let reasons: Vec<_> = plan.rejected.iter().map(|r| r.reason.as_str()).collect();
    assert_eq!(plan.rejected.len(), if made_symlink { 3 } else { 2 });
    assert!(reasons.iter().any(|r| r.contains("outside")));
    if made_symlink {
        assert!(reasons.iter().any(|r| r.contains("symlink")));
    } else {
        eprintln!("note: symlink creation not permitted here; symlink rejection not exercised");
    }
    assert!(reasons.iter().any(|r| r.contains("absolute")));
}

#[test]
fn cancel_before_walk_returns_cancelled_and_finds_little() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..300 {
        w(d.path(), &format!("a/b/c{}/f{i}", i % 5), b"x");
    }
    let ctl = Arc::new(ScanControl::new());
    ctl.cancel();
    let roots = vec![canonicalize(d.path()).unwrap()];
    assert_eq!(walk_with(&roots, &ScanOptions::default(), &ctl).unwrap_err(), Cancelled);
}

#[test]
fn canonical_paths_never_use_the_windows_verbatim_prefix() {
    let d = tempfile::tempdir().unwrap();
    let c = canonicalize(d.path()).unwrap();
    let text = c.to_string_lossy();
    assert!(!text.starts_with(r"\\?\"), "UI and Explorer must see a normal path, got {text}");
    // and the scan / archive layers hand out the same spelling
    w(&c, "a/x.txt", b"1");
    let r = walk(std::slice::from_ref(&c), &ScanOptions::default());
    assert!(r.files.iter().all(|f| !f.path.to_string_lossy().starts_with(r"\\?\")));
    assert!(canonical_or_self(&c.join("not/created/yet")).starts_with(&c));
}

#[test]
fn windows_system_and_app_data_folders_are_not_scanned() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "Docs/keep.txt", b"1");
    w(&root, "AppData/Local/huge/cache.bin", b"2");
    w(&root, "$RECYCLE.BIN/S-1-5/trash.txt", b"3");
    w(&root, "System Volume Information/restore.dat", b"4");
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let names: Vec<_> = r.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["keep.txt"], "{names:?}");
}

#[test]
fn verbatim_prefix_is_stripped_for_comparison_on_any_os() {
    // Pure string behaviour, so it is checked on macOS and Linux too, not only on Windows.
    assert_eq!(strip_verbatim_str(r"\\?\C:\Users\me\a.txt"), r"C:\Users\me\a.txt");
    assert_eq!(strip_verbatim_str(r"\\?\c:\x"), r"c:\x");
    assert_eq!(strip_verbatim_str(r"\\?\UNC\srv\share\f"), r"\\srv\share\f");
    assert_eq!(strip_verbatim_str(r"C:\already\plain"), r"C:\already\plain");
    assert_eq!(strip_verbatim_str("/Users/me/x"), "/Users/me/x");
    assert_eq!(strip_verbatim_str(r"\\?\GLOBALROOT\Device\x"), r"\\?\GLOBALROOT\Device\x", "device paths are left alone");
    assert_eq!(strip_verbatim_str(""), "");
    assert_eq!(strip_verbatim_str(r"\\?\C"), r"\\?\C", "too short to be a drive path");
}

#[cfg(windows)]
#[test]
fn a_verbatim_file_path_is_inside_a_plain_root_for_comparison() {
    // What a path over 260 characters looks like after canonicalize: dunce must keep \\?\.
    assert!(path_starts_with(Path::new(r"\\?\C:\Users\me\Downloads\deep\a.pdf"), Path::new(r"C:\Users\me\Downloads")));
    assert!(!path_starts_with(Path::new(r"\\?\C:\Users\other\a.pdf"), Path::new(r"C:\Users\me")));
    assert_eq!(path_strip_prefix(Path::new(r"\\?\C:\Users\me\Downloads\deep\a.pdf"), Path::new(r"C:\Users\me\Downloads")).unwrap(), Path::new(r"deep\a.pdf"));
}

#[cfg(not(windows))]
#[test]
fn path_comparison_helpers_behave_like_std_off_windows() {
    assert!(path_starts_with(Path::new("/a/b/c"), Path::new("/a/b")));
    assert!(!path_starts_with(Path::new("/a/bc"), Path::new("/a/b")), "component-wise, not text prefix");
    assert_eq!(path_strip_prefix(Path::new("/a/b/c.txt"), Path::new("/a/b")).unwrap(), Path::new("c.txt"));
    assert!(path_strip_prefix(Path::new("/x/y"), Path::new("/a/b")).is_none());
}

#[test]
fn a_scan_root_that_sits_inside_an_excluded_name_still_returns_its_files() {
    // CI temp folders live under ...\AppData\Local\Temp. The excluded names only prune
    // folders met while descending, never the folder the user chose to scan.
    let d = tempfile::tempdir().unwrap();
    let base = canonicalize(d.path()).unwrap();
    let root = base.join("AppData").join("Local").join("Library").join("scanme");
    w(&root, "keep.txt", b"1");
    w(&root, "sub/also.txt", b"2");
    w(&root, "node_modules/skipped.txt", b"3"); // an excluded folder BELOW the root still prunes
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let mut names: Vec<_> = r.files.iter().map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, vec!["also.txt", "keep.txt"], "{names:?}");
}

// ---------- edge cases found in the final audit (each written before its fix) ----------

#[test]
fn a_busy_file_is_retried_but_a_real_error_is_not() {
    use std::cell::Cell;
    use std::io::{Error, ErrorKind};
    let tries = Cell::new(0);
    // not busy (e.g. NotFound): returned at once, no retry
    let r: std::io::Result<()> = retry_if_busy(5, std::time::Duration::ZERO, || {
        tries.set(tries.get() + 1);
        Err(Error::from(ErrorKind::NotFound))
    });
    assert!(r.is_err());
    assert_eq!(tries.get(), 1, "a real error must not be retried");
    // success on the first try
    tries.set(0);
    assert!(
        retry_if_busy(5, std::time::Duration::ZERO, || {
            tries.set(tries.get() + 1);
            Ok(7)
        })
        .unwrap()
            == 7
    );
    assert_eq!(tries.get(), 1);
    // On Windows, "sharing violation" (32) clears after a few tries; elsewhere it is not treated as busy.
    tries.set(0);
    let r: std::io::Result<()> = retry_if_busy(5, std::time::Duration::ZERO, || {
        tries.set(tries.get() + 1);
        if tries.get() < 3 {
            Err(Error::from_raw_os_error(32))
        } else {
            Ok(())
        }
    });
    if cfg!(windows) {
        assert!(r.is_ok());
        assert_eq!(tries.get(), 3);
    } else {
        assert!(r.is_err());
        assert_eq!(tries.get(), 1);
    }
    // never loops forever
    tries.set(0);
    let r: std::io::Result<()> = retry_if_busy(4, std::time::Duration::ZERO, || {
        tries.set(tries.get() + 1);
        Err(Error::from_raw_os_error(32))
    });
    assert!(r.is_err());
    assert!(tries.get() <= 4);
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_name_that_is_not_valid_text_is_skipped_and_reported_not_a_scan_failure() {
    use std::os::unix::ffi::OsStrExt;
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "good.txt", b"1");
    let bad = root.join(std::ffi::OsStr::from_bytes(b"bad\xff\xfe.txt"));
    fs::write(&bad, b"2").unwrap();
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    assert_eq!(r.files.len(), 1, "only the valid name is listed");
    assert_eq!(r.skipped.len(), 1, "{:?}", r.skipped);
    assert!(r.skipped[0].reason.contains("not valid text"));
    // everything that is listed can be serialised for the interface
    assert!(serde_json::to_string(&r.files).is_ok());
}

#[test]
fn only_paths_that_are_valid_text_may_be_listed() {
    assert!(unlistable_reason(Path::new("/Users/me/ملف 🎉.txt")).is_none(), "non-Latin and emoji names are fine");
    assert!(unlistable_reason(Path::new(r"C:\Users\me\日本語.txt")).is_none());
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bad = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/bad\xff\xfe.txt"));
        assert_eq!(unlistable_reason(bad), Some("the file name is not valid text"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        // a lone surrogate is legal in a Windows file name but is not valid Unicode text
        let bad = PathBuf::from(std::ffi::OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd800, 0x2e, 0x74]));
        assert_eq!(unlistable_reason(&bad), Some("the file name is not valid text"));
    }
}

#[test]
fn windows_busy_codes_are_recognised_and_only_on_windows() {
    for code in [5, 32, 33] {
        assert!(busy_code(Some(code), true), "{code} is 'in use' on Windows");
        assert!(!busy_code(Some(code), false), "{code} is NOT a retryable error elsewhere");
    }
    for code in [None, Some(2), Some(3), Some(17), Some(112), Some(123)] {
        assert!(!busy_code(code, true), "{code:?} (not found, exists, disk full, bad name) must not be retried");
    }
}

#[test]
fn the_same_folder_chosen_twice_is_scanned_once() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "a.txt", b"x");
    let r = walk(&[root.clone(), root.clone()], &ScanOptions::default());
    assert_eq!(r.files.len(), 1);
}

#[cfg(unix)]
#[test]
fn a_group_made_only_of_hard_links_reclaims_nothing() {
    let d = tempfile::tempdir().unwrap();
    let root = canonicalize(d.path()).unwrap();
    w(&root, "a.txt", b"shared data");
    fs::hard_link(root.join("a.txt"), root.join("b.txt")).unwrap();
    let r = walk(std::slice::from_ref(&root), &ScanOptions::default());
    let rep = find_duplicates(&r.files, &mut HashCache::memory(), 1);
    let freed: u64 = rep.groups.iter().map(|g| g.wasted_bytes).sum();
    assert_eq!(freed, 0, "archiving one name of a hard link frees no space");
}

#[test]
fn windows_and_unix_line_endings_show_as_a_difference_not_a_crash() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "unix.txt", b"a\nb\nc\n");
    w(&r, "win.txt", b"a\r\nb\r\nc\r\n");
    let c = compare_files(&r.join("unix.txt"), &r.join("win.txt")).unwrap();
    assert!(!c.identical, "the bytes differ");
    // and the answer must still be usable: either a diff, or a clear reason
    assert!(c.diff.is_some() || c.reason.is_some());
}

#[test]
fn invalid_utf8_text_is_treated_as_not_plain_text() {
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    w(&r, "a.txt", &[0xFF, 0xFE, b'h', b'i']);
    w(&r, "b.txt", &[0xFF, 0xFE, b'h', b'o']);
    let c = compare_files(&r.join("a.txt"), &r.join("b.txt")).unwrap();
    assert!(c.diff.is_none() && c.reason.is_some());
}

#[test]
fn with_nested_scanned_folders_the_deepest_one_decides_what_is_hidden() {
    let now = 1_000_000_000;
    // two chosen folders, one inside the other; the inner one is itself a dot-folder
    let roots = vec![PathBuf::from("/h/work"), PathBuf::from("/h/work/.notes")];
    let files = vec![fe("/h/work/.notes/todo.txt", 1, now - 5), fe("/h/work/.notes/.trash/x", 1, now - 5), fe("/h/work/a.txt", 1, now - 5)];
    let names: Vec<String> = recent_files_in(&files, &roots, now, 7, 50).iter().map(|h| h.path.to_string_lossy().into_owned()).collect();
    assert!(names.contains(&"/h/work/.notes/todo.txt".to_string()), "the deeper chosen folder makes `.notes` visible: {names:?}");
    assert!(!names.iter().any(|n| n.contains(".trash")), "{names:?}");
    assert!(names.contains(&"/h/work/a.txt".to_string()));
}

// ======================================================================= v0.3

#[test]
fn synced_folders_are_recognised_by_where_they_are_not_by_a_name_anywhere() {
    let home = PathBuf::from("/Users/me");
    let p = |s: &str| synced_provider(Path::new(s), &home);
    assert_eq!(p("/Users/me/OneDrive/work/app"), Some("OneDrive"));
    assert_eq!(p("/Users/me/OneDrive - IBM/work/app"), Some("OneDrive"));
    assert_eq!(p("/Users/me/Dropbox/app"), Some("Dropbox"));
    assert_eq!(p("/Users/me/Library/CloudStorage/OneDrive-IBM/app"), Some("OneDrive"));
    assert_eq!(p("/Users/me/Library/CloudStorage/GoogleDrive-me@x.com/My Drive/app"), Some("Google Drive"));
    assert_eq!(p("/Users/me/Library/Mobile Documents/com~apple~CloudDocs/app"), Some("iCloud Drive"));
    assert_eq!(p("/Users/me/Google Drive/app"), Some("Google Drive"));
    // NOT synced: a folder that merely contains the word elsewhere, or sits outside home
    assert_eq!(p("/Users/me/Code/Dropbox-clone"), None);
    assert_eq!(p("/Users/me/Code/OneDrive/app"), None, "only a top-level sync folder counts");
    assert_eq!(p("/Users/me/Code/app"), None);
    assert_eq!(p("/Volumes/OneDrive/app"), None);
    assert_eq!(p("/Users/me/Library/Caches/x"), None);
    assert_eq!(p("/Users/me"), None);
    // Windows spelling: backslash paths only split into folders on Windows itself.
    #[cfg(windows)]
    {
        let wh = PathBuf::from(r"C:\Users\Me");
        assert_eq!(synced_provider(Path::new(r"C:\Users\Me\OneDrive - IBM\Documents\app"), &wh), Some("OneDrive"));
        assert_eq!(synced_provider(Path::new(r"C:\Users\Me\onedrive\app"), &wh), Some("OneDrive"), "case-insensitive");
        assert_eq!(synced_provider(Path::new(r"C:\Users\Me\Code\app"), &wh), None);
    }
}

#[test]
fn a_busy_machine_never_makes_a_scan_silently_return_nothing() {
    // The walk used to run on rayon's shared pool and give up after one second if that pool was busy,
    // returning NO files and one "skipped" entry. A scan that starts while other work holds every
    // pool thread (a second scan, the picture checker, a test run in parallel) then looked empty.
    // Occupy every thread of the shared pool for longer than that second, then scan.
    let d = tempfile::tempdir().unwrap();
    let r = canonicalize(d.path()).unwrap();
    for i in 0..30 {
        w(&r, &format!("d{}/f{i}.txt", i % 5), b"content");
    }
    let threads = rayon::current_num_threads().max(2);
    let release = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let started = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for _ in 0..threads {
        let (rel, st) = (release.clone(), started.clone());
        rayon::spawn(move || {
            st.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            while !rel.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
    }
    while started.load(std::sync::atomic::Ordering::SeqCst) < threads {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // free the pool again after 2.5 s: longer than the old one-second give-up
    let rel2 = release.clone();
    let freer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2500));
        rel2.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let walked = scan(&r);
    release.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = freer.join();
    assert_eq!(walked.files.len(), 30, "the scan came back with {} of 30 files; skipped = {:?}", walked.files.len(), walked.skipped);
    assert!(walked.skipped.is_empty(), "{:?}", walked.skipped);
}

#[test]
fn lock_ok_works_after_a_thread_panicked_while_holding_the_lock() {
    use nexus_core::platform::LockOk;
    let m = std::sync::Arc::new(std::sync::Mutex::new(5));
    let m2 = std::sync::Arc::clone(&m);
    let _ = std::thread::spawn(move || {
        let _g = m2.lock().unwrap();
        panic!("died holding the lock");
    })
    .join();
    assert!(m.is_poisoned(), "the test must really poison the lock");
    *m.lock_ok() += 1;
    assert_eq!(*m.lock_ok(), 6);
}

#[cfg(windows)]
mod windows_only {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn paths_beyond_260_characters_can_be_scanned_archived_and_undone() {
        let d = tempfile::tempdir().unwrap();
        let root = canonicalize(d.path()).unwrap();
        // 6 folders x 50 chars pushes the full path well past MAX_PATH (260).
        let mut deep = root.join("W");
        for i in 0..6 {
            deep = deep.join(format!("{:0>50}", i));
        }
        // Spell a path in the \\?\ form exactly once. The temp folder from `canonicalize` may
        // already be in that form (dunce keeps it when the path is too long), and prefixing it
        // a second time is an invalid name (os error 123), which is what made this fail on CI.
        let verbatim = |p: &Path| {
            let t = p.to_string_lossy();
            if t.starts_with(r"\\?\") {
                p.to_path_buf()
            } else {
                PathBuf::from(format!(r"\\?\{t}"))
            }
        };
        fs::create_dir_all(verbatim(&deep)).unwrap();
        let file = deep.join("long.pdf");
        fs::write(verbatim(&file), b"long path content").unwrap();
        assert!(file.to_string_lossy().len() > 260);

        let r = walk(&[root.join("W")], &ScanOptions::default());
        assert!(r.files.iter().any(|f| f.path.ends_with("long.pdf")), "scan must find a >260 char path");

        let archive = root.join("A");
        let plan = plan_archive(std::slice::from_ref(&file), std::slice::from_ref(&root), &archive);
        assert_eq!(plan.moves.len(), 1, "{:?}", plan.rejected);
        let res = execute_archive(&plan, &archive).unwrap();
        assert_eq!(res.moved, 1, "{:?}", res.failed);
        assert!(!verbatim(&file).exists());
        assert_eq!(undo_batch(&archive, &plan.batch_id).unwrap().restored, 1);
        assert_eq!(fs::read(verbatim(&file)).unwrap(), b"long path content");
    }

    #[test]
    fn a_file_open_in_another_program_is_never_lost_or_duplicated() {
        // On Windows a program can hold a file so that other programs cannot rename or delete
        // it. Whether `rename` is refused depends on the share mode the holder used, so this
        // checks the property that must hold either way, instead of assuming one outcome:
        //   the file exists EXACTLY ONCE afterwards, with its content intact, and the result
        //   reported to the user agrees with where the file really is.
        let d = tempfile::tempdir().unwrap();
        let root = canonicalize(d.path()).unwrap();
        let (watch, dest, journal) = (root.join("W"), root.join("X"), root.join("J"));
        w(&watch, "locked.pdf", b"in use");
        // No sharing at all, like Word or a PDF viewer holding the file.
        let _held = fs::OpenOptions::new().read(true).share_mode(0).open(watch.join("locked.pdf")).unwrap();
        let mut r = rule("PDFs", &watch, &dest);
        r.extensions = vec!["pdf".into()];
        let plan = plan_rules(&RuleSet { rules: vec![r] }, &scan_files(&watch), now_unix());
        assert_eq!(plan.moves.len(), 1, "{plan:?}");
        let res = execute_rule_plan(&plan, &journal).unwrap();

        let (src, dst) = (watch.join("locked.pdf"), dest.join("locked.pdf"));
        assert_eq!(src.exists() as u8 + dst.exists() as u8, 1, "must exist exactly once (moved: {}, failed: {:?})", res.moved, res.failed);
        if res.moved == 1 {
            assert!(dst.exists() && res.failed.is_empty(), "reported as moved, so it must be at the destination");
        } else {
            assert!(src.exists() && !dst.exists(), "reported as failed, so the original stays and no copy is left");
            assert_eq!(res.failed.len(), 1);
        }
        let survivor = if src.exists() { &src } else { &dst };
        drop(_held);
        assert_eq!(fs::read(survivor).unwrap(), b"in use", "content intact");
    }

    #[test]
    fn hidden_and_system_files_are_recognised_by_attribute() {
        use std::process::Command;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("desktop.ini");
        fs::write(&f, b"[.ShellClassInfo]").unwrap();
        assert!(Command::new("attrib").args(["+h", "+s"]).arg(&f).status().unwrap().success());
        assert!(is_hidden_or_system(&fs::metadata(&f).unwrap()));
        let plain = d.path().join("plain.txt");
        fs::write(&plain, b"x").unwrap();
        assert!(!is_hidden_or_system(&fs::metadata(&plain).unwrap()));
    }

    #[test]
    fn explorer_paths_use_backslashes_and_no_verbatim_prefix() {
        let d = tempfile::tempdir().unwrap();
        let c = canonicalize(d.path()).unwrap();
        assert!(c.to_string_lossy().contains('\\'));
        assert!(!c.to_string_lossy().starts_with(r"\\?\"));
        assert!(c.is_absolute());
    }
}
