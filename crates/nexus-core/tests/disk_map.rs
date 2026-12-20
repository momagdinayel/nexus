#![allow(unused_imports)]

mod common;
use common::{scan, w, Rng};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ======================================================================= disk map + treemap

fn fe(path: &Path, size: u64) -> FileEntry {
    FileEntry { path: path.to_path_buf(), size, mtime: 0, identity: None }
}
fn setup() -> (PathBuf, Vec<FileEntry>) {
    let r = PathBuf::from(if cfg!(windows) { r"C:\scan" } else { "/scan" });
    let f = |rel: &str, n: u64| fe(&r.join(rel), n);
    (r.clone(), vec![f("a/big.bin", 1000), f("a/sub/x.txt", 200), f("a/sub/y.txt", 300), f("b/small.txt", 50), f("top.txt", 700), f("c/deep/er/z.dat", 400)])
}

#[test]
fn the_root_lists_its_folders_and_files_biggest_first_with_everything_below_counted() {
    let (r, files) = setup();
    let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
    let rows: Vec<(String, u64, usize, bool)> = m.entries.iter().map(|e| (e.name.clone(), e.bytes, e.files, e.is_folder)).collect();
    assert_eq!(rows, vec![("a".into(), 1500, 3, true), ("top.txt".into(), 700, 1, false), ("c".into(), 400, 1, true), ("b".into(), 50, 1, true),]);
    assert_eq!((m.total_bytes, m.total_files), (2650, 6));
    assert_eq!(m.entries.iter().map(|e| e.bytes).sum::<u64>(), m.total_bytes, "the boxes add up to the folder");
}

#[test]
fn drilling_into_a_folder_shows_only_what_is_inside_it() {
    let (r, files) = setup();
    let m = disk_map(&files, std::slice::from_ref(&r), &r.join("a")).unwrap();
    assert_eq!(m.entries.iter().map(|e| (e.name.as_str(), e.bytes)).collect::<Vec<_>>(), vec![("big.bin", 1000), ("sub", 500)]);
    assert_eq!(m.total_bytes, 1500);
    let m = disk_map(&files, std::slice::from_ref(&r), &r.join("c/deep")).unwrap();
    assert_eq!(m.entries.len(), 1);
    assert_eq!(m.entries[0].name, "er");
    assert!(m.entries[0].is_folder);
    assert_eq!(m.entries[0].path, r.join("c/deep/er"));
}

#[test]
fn a_folder_that_was_not_scanned_or_is_outside_every_chosen_folder_cannot_be_asked_about() {
    let (r, files) = setup();
    assert!(disk_map(&files, std::slice::from_ref(&r), &r.parent().unwrap().join("elsewhere")).is_none());
    assert!(disk_map(&files, std::slice::from_ref(&r), r.parent().unwrap()).is_none(), "the parent of a chosen folder is outside it");
    let sibling = PathBuf::from(format!("{}_other", r.display()));
    assert!(disk_map(&files, std::slice::from_ref(&r), &sibling).is_none(), "a name that merely starts the same is not inside");
    assert!(disk_map(&files, &[], &r).is_none());
}

#[test]
fn an_empty_or_unknown_folder_inside_a_root_answers_with_no_entries_not_an_error() {
    let (r, files) = setup();
    let m = disk_map(&files, std::slice::from_ref(&r), &r.join("nothing_here")).unwrap();
    assert!(m.entries.is_empty());
    assert_eq!((m.total_bytes, m.total_files), (0, 0));
}

#[test]
fn a_file_is_not_treated_as_a_folder_even_when_it_is_asked_about() {
    let (r, files) = setup();
    let m = disk_map(&files, std::slice::from_ref(&r), &r.join("top.txt")).unwrap();
    assert!(m.entries.is_empty(), "a file has nothing inside it");
}

#[test]
fn more_boxes_than_the_limit_are_folded_into_other_and_nothing_is_lost() {
    let r = PathBuf::from(if cfg!(windows) { r"C:\many" } else { "/many" });
    let n = MAX_MAP_ENTRIES + 25;
    let files: Vec<FileEntry> = (0..n).map(|i| fe(&r.join(format!("f{i:03}.bin")), 1000 - i as u64)).collect();
    let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
    assert_eq!(m.entries.len(), MAX_MAP_ENTRIES);
    assert_eq!(m.other_count, 25);
    assert_eq!(m.entries.iter().map(|e| e.bytes).sum::<u64>() + m.other_bytes, m.total_bytes);
    assert!(
        m.entries.last().unwrap().bytes >= files.iter().map(|f| f.size).filter(|&s| s < m.entries.last().unwrap().bytes).max().unwrap_or(0),
        "the biggest are the ones kept"
    );
}

#[test]
fn equal_sizes_have_a_stable_order_and_huge_sizes_cannot_overflow() {
    let r = PathBuf::from(if cfg!(windows) { r"C:\eq" } else { "/eq" });
    let files = vec![fe(&r.join("b"), u64::MAX), fe(&r.join("a"), u64::MAX), fe(&r.join("c"), 5)];
    let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
    assert_eq!(m.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["a", "b", "c"]);
    assert_eq!(m.total_bytes, u64::MAX, "saturates instead of wrapping");
    // two files in one folder whose sizes add past u64::MAX: the FOLDER's size must not wrap to a
    // tiny number and sort to the bottom of the map
    let files = vec![fe(&r.join("dir/a"), u64::MAX - 1), fe(&r.join("dir/b"), 10), fe(&r.join("small"), 5)];
    let m = disk_map(&files, std::slice::from_ref(&r), &r).unwrap();
    assert_eq!(m.entries[0].name, "dir");
    assert_eq!(m.entries[0].bytes, u64::MAX, "the folder's own size saturates too");
}

// ---------------- treemap geometry

fn area(r: &Rect) -> f64 {
    r.w * r.h
}
fn overlap(a: &Rect, b: &Rect) -> f64 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    if w > 1e-9 && h > 1e-9 {
        w * h
    } else {
        0.0
    }
}
const B: Rect = Rect { x: 0.0, y: 0.0, w: 100.0, h: 60.0 };

#[test]
fn the_boxes_fill_the_space_exactly_and_each_area_matches_its_size() {
    let sizes = [600u64, 300, 150, 100, 50, 25, 10, 5];
    let boxes = treemap_layout(&sizes, B);
    let total: u64 = sizes.iter().sum();
    let mut sum = 0.0;
    for (s, b) in sizes.iter().zip(&boxes) {
        let want = area(&B) * *s as f64 / total as f64;
        assert!((area(b) - want).abs() < 1e-6, "size {s}: area {} wanted {want}", area(b));
        sum += area(b);
    }
    assert!((sum - area(&B)).abs() < 1e-6, "the boxes cover the whole space: {sum}");
}

#[test]
fn boxes_stay_inside_the_space_and_never_overlap() {
    let sizes = [900u64, 500, 500, 300, 200, 120, 80, 40, 20, 10, 5, 1];
    let boxes = treemap_layout(&sizes, B);
    for b in &boxes {
        assert!(b.x >= -1e-9 && b.y >= -1e-9 && b.x + b.w <= B.w + 1e-9 && b.y + b.h <= B.h + 1e-9, "{b:?} leaves the space");
    }
    for i in 0..boxes.len() {
        for j in (i + 1)..boxes.len() {
            assert!(overlap(&boxes[i], &boxes[j]) < 1e-6, "{i} and {j} overlap: {:?} {:?}", boxes[i], boxes[j]);
        }
    }
}

#[test]
fn it_works_for_any_input_without_nan_or_negative_boxes() {
    let mut rng = Rng(0xD15C_0001);
    for _ in 0..2000 {
        let n = 1 + rng.below(40);
        let mut sizes: Vec<u64> = (0..n)
            .map(|_| match rng.below(5) {
                0 => 0,
                1 => 1,
                2 => rng.next() % 1000,
                3 => rng.next() % 1_000_000_000,
                _ => rng.next() >> rng.below(60),
            })
            .collect();
        sizes.sort_by(|a, b| b.cmp(a));
        let bounds = Rect { x: (rng.below(50)) as f64, y: (rng.below(50)) as f64, w: 1.0 + rng.below(2000) as f64, h: 1.0 + rng.below(2000) as f64 };
        let boxes = treemap_layout(&sizes, bounds);
        assert_eq!(boxes.len(), sizes.len());
        let total: f64 = sizes.iter().map(|&s| s as f64).sum();
        let mut covered = 0.0;
        for (s, b) in sizes.iter().zip(&boxes) {
            assert!(b.x.is_finite() && b.y.is_finite() && b.w.is_finite() && b.h.is_finite(), "{sizes:?} {b:?}");
            assert!(b.w >= 0.0 && b.h >= 0.0, "negative box {b:?} for {sizes:?}");
            // Tolerance scales with the space: with sizes a billion times apart, a box can drift by a
            // few millionths of the space through ordinary floating-point rounding. It must never
            // be more than that.
            let tol = 1e-6 * bounds.w.max(bounds.h) + 1e-9;
            let (right, bottom) = (bounds.x + bounds.w, bounds.y + bounds.h);
            let inside = b.x >= bounds.x - tol && b.y >= bounds.y - tol && b.x + b.w <= right + tol && b.y + b.h <= bottom + tol;
            // A box with no area (a zero size, or one squeezed out by enormous neighbours) sits at
            // an edge and is allowed to lie ON it; only boxes you can see must be inside.
            if area(b) > 1e-6 {
                assert!(inside, "{b:?} outside {bounds:?} by more than {tol}");
            }
            if *s == 0 {
                assert!(area(b) < 1e-9, "a zero size gets no area");
            }
            covered += area(b);
        }
        if total > 0.0 {
            assert!((covered - bounds.w * bounds.h).abs() < 1e-3 * bounds.w * bounds.h + 1e-6, "coverage {covered} of {}", bounds.w * bounds.h);
        }
    }
}

#[test]
fn a_size_of_zero_is_given_no_area_and_never_pushes_the_others_around() {
    let with_zero = treemap_layout(&[500, 300, 0, 0], B);
    let without = treemap_layout(&[500, 300], B);
    assert_eq!(&with_zero[..2], &without[..], "zero-size entries must not change where the real ones go");
    assert!(area(&with_zero[2]) == 0.0 && area(&with_zero[3]) == 0.0);
    // and a zero in the MIDDLE of an unsorted list (callers should sort, but must not get garbage)
    let odd = treemap_layout(&[500, 0, 300], B);
    assert!(odd.iter().all(|b| b.w.is_finite() && b.h.is_finite() && b.w >= 0.0 && b.h >= 0.0), "{odd:?}");
}

#[test]
fn degenerate_input_gives_zero_boxes_not_a_crash() {
    assert!(treemap_layout(&[], B).is_empty());
    for b in treemap_layout(&[0, 0, 0], B) {
        assert_eq!(area(&b), 0.0);
    }
    for bounds in [
        Rect { x: 0.0, y: 0.0, w: 0.0, h: 50.0 },
        Rect { x: 0.0, y: 0.0, w: 50.0, h: -3.0 },
        Rect { x: 0.0, y: 0.0, w: f64::NAN, h: 5.0 },
        Rect { x: 0.0, y: 0.0, w: f64::INFINITY, h: 5.0 },
    ] {
        for b in treemap_layout(&[5, 3, 1], bounds) {
            assert_eq!(area(&b), 0.0, "{bounds:?}");
        }
    }
    let one = treemap_layout(&[42], B);
    assert!((area(&one[0]) - area(&B)).abs() < 1e-9, "a single box takes everything");
}

#[test]
fn boxes_are_kept_close_to_square_so_their_labels_can_be_read() {
    // Twenty similar sizes in a wide space: a naive "slice" layout would make 5 x 60 slivers.
    let sizes: Vec<u64> = (0..20).map(|i| 100 - i).collect();
    let boxes = treemap_layout(&sizes, Rect { x: 0.0, y: 0.0, w: 100.0, h: 60.0 });
    let worst = boxes.iter().map(|b| (b.w / b.h).max(b.h / b.w)).fold(0.0, f64::max);
    assert!(worst < 3.0, "the worst box is {worst:.1}:1");
}

#[test]
fn the_same_input_always_gives_the_same_layout() {
    let sizes = [500u64, 400, 300, 200, 100];
    assert_eq!(treemap_layout(&sizes, B), treemap_layout(&sizes, B));
}
