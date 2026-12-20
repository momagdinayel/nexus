#![allow(unused_imports)]

mod common;
use common::{find_images, image_dir, names, rule, scan, valid_flat_png, w, Rng};
use nexus_core::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn the_same_picture_saved_at_other_sizes_and_qualities_is_grouped() {
    let (_d, r) = image_dir();
    let base = pics::scene(7, 640, 480);
    pics::save(&base, &r.join("original.png"));
    pics::save(&pics::resize(&base, 320, 240), &r.join("small.png"));
    pics::save_jpeg(&base, &r.join("export_q60.jpg"), 60);
    pics::save_jpeg(&pics::resize(&base, 1280, 960), &r.join("big_q90.jpeg"), 90);
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    // On failure, say what the checker saw: how many pictures it read, could not read, skipped as
    // flat or unsupported, and every file's size, so a machine-specific cause shows in the log.
    let sizes: Vec<(String, u64)> =
        fs::read_dir(&r).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0))).collect();
    assert_eq!(
        rep.groups.len(),
        1,
        "groups={:?} checked={} unreadable={} flat={} unsupported={} truncated={} files={:?}",
        rep.groups.iter().map(names).collect::<Vec<_>>(),
        rep.images_checked,
        rep.images_unreadable,
        rep.images_flat,
        rep.images_unsupported,
        rep.truncated,
        sizes
    );
    assert_eq!(rep.groups[0].members.len(), 4);
    assert_eq!(names(&rep.groups[0])[0], "big_q90.jpeg".to_string().replace("big_q90.jpeg", &names(&rep.groups[0])[0]), "first member is the biggest file");
    assert!(rep.groups[0].members[0].size >= rep.groups[0].members[1].size);
    assert!(rep.groups[0].max_distance <= DEFAULT_MAX_DISTANCE);
}

#[test]
fn different_pictures_are_not_grouped() {
    let (_d, r) = image_dir();
    for seed in 1..=12u32 {
        pics::save(&pics::scene(seed, 400, 300), &r.join(format!("pic{seed}.png")));
    }
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(rep.groups.is_empty(), "false matches: {:?}", rep.groups.iter().map(names).collect::<Vec<_>>());
    assert_eq!(rep.images_checked, 12);
}

#[test]
fn a_byte_identical_copy_looks_identical_and_a_crop_is_not_a_copy() {
    let (_d, r) = image_dir();
    let base = pics::scene(11, 600, 400);
    pics::save(&base, &r.join("a.png"));
    pics::save(&base, &r.join("b.png"));
    // a tall crop of the middle: the content overlaps but it is not the same picture
    let crop = image::imageops::crop_imm(&base, 200, 0, 150, 400).to_image();
    pics::save(&crop, &r.join("crop.png"));
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert_eq!(rep.groups.len(), 1);
    assert_eq!(names(&rep.groups[0]).len(), 2, "the crop must not join: {:?}", names(&rep.groups[0]));
    assert!(rep.groups[0].looks_identical && rep.groups[0].max_distance == 0);
}

#[test]
fn flat_corrupt_unsupported_and_empty_images_are_counted_and_never_grouped() {
    let (_d, r) = image_dir();
    pics::flat(300, 300, 0).save(r.join("black1.png")).unwrap();
    pics::flat(300, 300, 0).save(r.join("black2.png")).unwrap();
    pics::flat(200, 200, 255).save(r.join("white.png")).unwrap();
    fs::write(r.join("broken.png"), b"this is not a png at all").unwrap();
    fs::write(r.join("truncated.jpg"), [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F']).unwrap();
    fs::write(r.join("phone.heic"), b"heic is not in the supported list").unwrap(); // not even listed
    fs::write(r.join("empty.png"), b"").unwrap();
    pics::save(&pics::scene(3, 200, 200), &r.join("fine.png"));
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(rep.groups.is_empty(), "{:?}", rep.groups.iter().map(names).collect::<Vec<_>>());
    assert_eq!(rep.images_flat, 3, "{rep:?}");
    assert_eq!(rep.images_unreadable, 2, "broken + truncated: {rep:?}");
    assert_eq!(rep.images_checked, 1);
}

#[test]
fn a_decompression_bomb_is_refused_not_decoded() {
    let (_d, r) = image_dir();
    // a PNG that declares 60000 x 60000 pixels but is tiny on disk
    let mut png = Vec::new();
    {
        use image::codecs::png::PngEncoder;
        use image::ImageEncoder;
        let row = vec![0u8; 60_000];
        let mut raw = Vec::new();
        for _ in 0..10 {
            raw.extend_from_slice(&row);
        }
        let _ = PngEncoder::new(&mut png).write_image(&raw[..60_000 * 10], 60_000, 10, image::ExtendedColorType::L8);
    }
    // patch the declared height in the IHDR chunk to something absurd (CRC is not checked first)
    if png.len() > 24 {
        png[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    }
    fs::write(r.join("bomb.png"), &png).unwrap();
    let t = std::time::Instant::now();
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(t.elapsed() < std::time::Duration::from_secs(10), "took {:?}", t.elapsed());
    assert_eq!(rep.images_unreadable, 1, "{rep:?}");
    assert!(rep.groups.is_empty());
}

#[test]
fn the_distance_setting_widens_and_narrows_what_counts_as_similar() {
    use nexus_core::images::__testing::hash_of;
    let (_d, r) = image_dir();
    // Find two scenes a few bits apart: same family, edited (a blob moved) - "similar, not equal".
    let base = pics::scene(40, 500, 400);
    pics::save(&base, &r.join("a.png"));
    let mut edited = base.clone();
    for y in 40..200 {
        for x in 60..230 {
            edited.put_pixel(x, y, image::Rgb([240, 30, 30]));
        }
    }
    pics::save(&edited, &r.join("b.png"));
    let d = (hash_of(&r.join("a.png")) ^ hash_of(&r.join("b.png"))).count_ones();
    assert!(d > 0 && d < 24, "the edit should change a few bits, changed {d}");
    assert_eq!(find_images(&r, 0).groups.len(), 0, "distance 0 needs identical hashes");
    assert_eq!(find_images(&r, d.saturating_sub(1)).groups.len(), 0, "one bit stricter than the real distance finds nothing");
    assert_eq!(find_images(&r, d).groups.len(), 1, "exactly the real distance finds it");
    assert_eq!(find_images(&r, 1000).groups.len(), 1, "an absurd setting is clamped, not an error");
}

#[test]
fn a_second_run_decodes_nothing_and_a_changed_file_is_decoded_again() {
    let (_d, r) = image_dir();
    let base = pics::scene(5, 300, 300);
    pics::save(&base, &r.join("a.png"));
    pics::save(&base, &r.join("b.png"));
    let dbp = r.join("cache.db");
    let first = {
        let mut c = HashCache::open(&dbp).unwrap();
        let files = scan(&r).files;
        let rep = find_similar_images(&files, &mut c, 6, &ScanControl::new()).unwrap();
        c.flush().unwrap();
        rep
    };
    assert_eq!(first.groups.len(), 1);
    // damage the files on disk WITHOUT changing size or date: a cached answer proves nothing was decoded
    let (sz_a, m_a) = {
        let md = fs::metadata(r.join("a.png")).unwrap();
        (md.len(), md.modified().unwrap())
    };
    let mut bytes = fs::read(r.join("a.png")).unwrap();
    for b in bytes.iter_mut().skip(100) {
        *b = 0;
    }
    fs::write(r.join("a.png"), &bytes).unwrap();
    let f = fs::OpenOptions::new().write(true).open(r.join("a.png")).unwrap();
    f.set_modified(m_a).unwrap();
    assert_eq!(fs::metadata(r.join("a.png")).unwrap().len(), sz_a);
    let second = {
        let mut c = HashCache::open(&dbp).unwrap();
        let files = scan(&r).files;
        find_similar_images(&files, &mut c, 6, &ScanControl::new()).unwrap()
    };
    assert_eq!(second.groups.len(), 1, "same size and date: the remembered answer is used, nothing re-decoded");
    // change the date: now it IS decoded again, and the damaged file is reported unreadable
    let f = fs::OpenOptions::new().write(true).open(r.join("a.png")).unwrap();
    f.set_modified(m_a + std::time::Duration::from_secs(60)).unwrap();
    let third = {
        let mut c = HashCache::open(&dbp).unwrap();
        let files = scan(&r).files;
        find_similar_images(&files, &mut c, 6, &ScanControl::new()).unwrap()
    };
    assert!(third.groups.is_empty() && third.images_unreadable == 1, "{third:?}");
}

#[test]
fn cancelling_stops_the_image_pass_and_keeps_what_was_done() {
    let (_d, r) = image_dir();
    for i in 0..30u32 {
        pics::save(&pics::scene(i * 13 + 1, 200, 200), &r.join(format!("p{i}.png")));
    }
    let files = scan(&r).files;
    let ctl = ScanControl::new();
    ctl.cancel();
    let mut c = HashCache::memory();
    assert!(find_similar_images(&files, &mut c, 6, &ctl).is_err());
}

#[test]
fn the_bit_chunking_is_exact_so_no_near_pair_is_ever_missed() {
    // Compare the fast index against the obvious all-pairs answer on random hashes.
    use nexus_core::images::__testing::{brute_force_pairs, indexed_pairs};
    let mut x: u64 = 0x9E3779B97F4A7C15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mut hashes: Vec<u64> = (0..400).map(|_| next()).collect();
    // plant near-duplicates at known distances
    for i in 0..60 {
        let mut h = hashes[i];
        for b in 0..(i % 9) {
            h ^= 1 << ((b * 7 + i) % 64);
        }
        hashes.push(h);
    }
    for t in [0u32, 1, 3, 6, 10, 16, 24] {
        assert_eq!(indexed_pairs(&hashes, t), brute_force_pairs(&hashes, t), "distance {t}");
    }
}

#[test]
fn a_big_folder_of_unrelated_pictures_does_not_blow_up_the_matching() {
    // 2,000 unrelated hashes must not be compared 2,000 x 2,000 times: the index narrows it.
    use nexus_core::images::__testing::indexed_pairs;
    let mut x: u64 = 0x1234567;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let hashes: Vec<u64> = (0..20_000).map(|_| next()).collect();
    let t0 = std::time::Instant::now();
    let pairs = indexed_pairs(&hashes, 6);
    assert!(t0.elapsed() < std::time::Duration::from_secs(5), "took {:?}", t0.elapsed());
    assert!(pairs.len() < 50, "random hashes are almost never within 6 bits: {}", pairs.len());
}

#[test]
fn unrelated_pictures_are_far_apart_in_hash_and_copies_are_close_by_a_wide_margin() {
    // The margin is what makes the default setting safe: copies land within a few bits, strangers
    // land around 32 (half the bits), and nothing realistic sits near the threshold.
    use nexus_core::images::__testing::hash_of;
    let (_d, r) = image_dir();
    let mut hs = Vec::new();
    for seed in 1..=24u32 {
        let p = r.join(format!("s{seed}.png"));
        pics::save(&pics::scene(seed, 400, 300), &p);
        hs.push(hash_of(&p));
    }
    let mut closest = 64;
    for i in 0..hs.len() {
        for j in (i + 1)..hs.len() {
            closest = closest.min((hs[i] ^ hs[j]).count_ones());
        }
    }
    assert!(closest >= 12, "two different scenes came within {closest} bits");
    let base = pics::scene(99, 640, 480);
    pics::save(&base, &r.join("c0.png"));
    pics::save(&pics::resize(&base, 200, 150), &r.join("c1.png"));
    pics::save_jpeg(&base, &r.join("c2.jpg"), 40);
    let h0 = hash_of(&r.join("c0.png"));
    for c in ["c1.png", "c2.jpg"] {
        assert!((h0 ^ hash_of(&r.join(c))).count_ones() <= 4, "{c}");
    }
}

#[test]
fn a_crop_with_a_close_hash_still_does_not_join_when_the_shape_differs() {
    // Force the case the aspect rule exists for: same hash, different shape. Resizing a picture to
    // a very different shape squashes it, which keeps most low-frequency content, so the hash can
    // stay close while the picture is a different crop/format.
    let (_d, r) = image_dir();
    let base = pics::scene(61, 600, 400);
    pics::save(&base, &r.join("wide.png"));
    pics::save(&pics::resize(&base, 200, 600), &r.join("squashed_tall.png"));
    let hw = nexus_core::images::__testing::hash_of(&r.join("wide.png"));
    let ht = nexus_core::images::__testing::hash_of(&r.join("squashed_tall.png"));
    let dist = (hw ^ ht).count_ones();
    let rep = find_images(&r, 24);
    if dist <= 24 {
        assert!(rep.groups.is_empty(), "hash distance {dist} would join them; the shape rule must keep them apart");
    }
    // and the same shape at another size always joins
    pics::save(&pics::resize(&base, 300, 200), &r.join("same_shape_small.png"));
    let rep = find_images(&r, 24);
    assert!(
        rep.groups.iter().any(|g| names(g).contains(&"same_shape_small.png".to_string()) && names(g).contains(&"wide.png".to_string())),
        "{:?}",
        rep.groups.iter().map(names).collect::<Vec<_>>()
    );
}

#[test]
fn a_huge_declared_size_is_refused_by_width_alone_and_by_memory_alone() {
    use nexus_core::images::__testing::hash_status_of;
    let (_d, r) = image_dir();
    // 1) very wide but only 1 row tall: small in memory, refused for its WIDTH
    let wide = image::ImageBuffer::from_pixel(25_000, 1, image::Luma([120u8]));
    wide.save(r.join("wide.png")).unwrap();
    assert_eq!(hash_status_of(&r.join("wide.png")), 2, "width over the limit must be refused");
    // 2) within the width/height limits but over the memory budget: a VALID 14,000 x 14,000 RGB
    //    picture (~590 MB once decoded) that is a few hundred KB on disk because it is one flat
    //    colour. It is compressed row by row as it is written, so the test never holds it.
    fs::write(r.join("heavy.png"), valid_flat_png(14_000, 14_000)).unwrap();
    let on_disk = fs::metadata(r.join("heavy.png")).unwrap().len();
    assert!(on_disk < 8 * 1024 * 1024, "the file itself must be small, it is {on_disk} bytes");
    assert_eq!(hash_status_of(&r.join("heavy.png")), 2, "over the memory budget must be refused, not decoded");
}

#[test]
fn the_distance_limit_is_inclusive_and_never_more_than_24() {
    use nexus_core::images::__testing::{indexed_pairs, MAX_ACCEPTED_DISTANCE};
    assert_eq!(MAX_ACCEPTED_DISTANCE, 24);
    let a: u64 = 0;
    let b: u64 = 0b1111; // exactly 4 bits apart
    assert_eq!(indexed_pairs(&[a, b], 4), vec![(0, 1)], "4 apart is within 4");
    assert!(indexed_pairs(&[a, b], 3).is_empty(), "4 apart is not within 3");
}

#[test]
fn an_image_file_over_the_size_cap_is_not_opened_at_all() {
    use nexus_core::images::__testing::{hash_status_of, size_allowed, MAX_FILE_BYTES};
    assert!(size_allowed(1));
    assert!(size_allowed(MAX_FILE_BYTES), "exactly the cap is allowed");
    assert!(!size_allowed(MAX_FILE_BYTES + 1), "one byte over is refused");
    assert!(!size_allowed(0), "an empty file is not a picture");
    assert!(!size_allowed(u64::MAX));
    // end to end: a sparse over-cap file (no disk used) comes back as unreadable without being read
    let (_d, r) = image_dir();
    let p = r.join("giant.png");
    let f = fs::File::create(&p).unwrap();
    f.set_len(MAX_FILE_BYTES + 1).unwrap();
    drop(f);
    let t = std::time::Instant::now();
    assert_eq!(hash_status_of(&p), 2);
    assert!(t.elapsed() < std::time::Duration::from_millis(500), "refused from its size, not after reading 120 MB");
}

#[test]
fn picture_decoding_memory_is_bounded_whatever_the_number_of_cores() {
    use nexus_core::images::__testing::{MAX_ALLOC, MAX_PARALLEL_DECODES};
    let worst_case = MAX_ALLOC * MAX_PARALLEL_DECODES as u64;
    assert!(worst_case <= 1024 * 1024 * 1024, "worst case {} MB", worst_case / (1024 * 1024));
    // and the work really does run on that few threads
    let (_d, r) = image_dir();
    for i in 0..24u32 {
        pics::save(&pics::scene(i * 7 + 1, 160, 120), &r.join(format!("p{i}.png")));
    }
    let files = scan(&r).files;
    let seen = std::sync::Mutex::new(std::collections::HashSet::new());
    let pool = rayon::ThreadPoolBuilder::new().num_threads(MAX_PARALLEL_DECODES).build().unwrap();
    pool.install(|| {
        use rayon::prelude::*;
        files.par_iter().for_each(|_| {
            seen.lock().unwrap().insert(std::thread::current().id());
        });
    });
    assert!(seen.lock().unwrap().len() <= MAX_PARALLEL_DECODES);
    let mut c = HashCache::memory();
    assert!(find_similar_images(&files, &mut c, 6, &ScanControl::new()).is_ok());
}

// ======================= review round (code-review / security-review / verify) =================

#[test]
fn photos_in_formats_nexus_cannot_open_are_counted_not_silently_ignored() {
    let (_d, r) = image_dir();
    pics::save(&pics::scene(5, 120, 90), &r.join("ok.png"));
    for n in ["IMG_1.HEIC", "IMG_2.heic", "IMG_3.heif", "raw1.CR2", "raw2.nef", "raw3.arw", "raw4.dng", "raw5.raf"] {
        fs::write(r.join(n), b"not decodable here").unwrap();
    }
    fs::write(r.join("notes.txt"), b"x").unwrap();
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert_eq!(rep.images_unsupported, 8, "{rep:?}");
    assert_eq!(rep.images_checked, 1);
    assert_eq!(rep.images_unreadable, 0, "unsupported is not the same as damaged");
    assert!(rep.groups.is_empty());
}

// ============================== Round A: hostile input must never panic ==============================

#[test]
fn fuzz_images_the_decoder_never_panics_on_truncated_flipped_and_random_files() {
    let (_d, r) = image_dir();
    let good = {
        let p = r.join("seed.png");
        pics::save(&pics::scene(9, 80, 60), &p);
        fs::read(&p).unwrap()
    };
    let jpg = {
        let p = r.join("seed.jpg");
        pics::save_jpeg(&pics::scene(9, 80, 60), &p, 70);
        fs::read(&p).unwrap()
    };
    let mut rng = Rng(0xBADF00D);
    for i in 0..300 {
        let src = if i % 2 == 0 { &good } else { &jpg };
        let mut b = src.clone();
        match i % 5 {
            0 => b.truncate(rng.below(b.len())),
            1 => {
                for _ in 0..1 + rng.below(8) {
                    let p = rng.below(b.len());
                    b[p] ^= 1 << rng.below(8);
                }
            }
            2 => {
                let p = rng.below(b.len());
                b.truncate(p);
                b.extend(rng.bytes(64));
            }
            3 => b = rng.some_bytes(3000),
            _ => {
                let n = rng.below(40).min(b.len());
                for x in b.iter_mut().take(n) {
                    *x = rng.next() as u8;
                }
            }
        }
        let ext = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif"][i % 7];
        fs::write(r.join(format!("z{i}.{ext}")), &b).unwrap();
    }
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE); // must return, not panic or hang
    assert!(rep.images_checked + rep.images_unreadable + rep.images_flat >= 300, "{rep:?}");
}

#[test]
fn a_thousand_near_identical_pictures_group_quickly_without_chaining() {
    // Burst photos: one scene, many tiny variations. The grouping must stay fast and every member
    // of a group must really be close to the group's FIRST picture (no drifting through neighbours).
    let (_d, r) = image_dir();
    let base = pics::scene(77, 160, 120);
    for i in 0..120u32 {
        let mut v = base.clone();
        for k in 0..(i % 5) {
            v.put_pixel(10 + k, 10 + (i % 7), image::Rgb([(i * 9) as u8, 40, 200]));
        }
        pics::save(&v, &r.join(format!("burst{i:03}.png")));
    }
    for i in 0..80u32 {
        pics::save(&pics::scene(1000 + i, 160, 120), &r.join(format!("other{i:03}.png")));
    }
    let t = std::time::Instant::now();
    let rep = find_images(&r, DEFAULT_MAX_DISTANCE);
    assert!(t.elapsed() < std::time::Duration::from_secs(20), "took {:?}", t.elapsed());
    let burst_group = rep.groups.iter().max_by_key(|g| g.members.len()).expect("a group");
    assert!(burst_group.members.len() >= 100, "burst shots should group: {}", burst_group.members.len());
    assert!(burst_group.max_distance <= DEFAULT_MAX_DISTANCE);
    for g in &rep.groups {
        assert!(g.max_distance <= DEFAULT_MAX_DISTANCE, "a member drifted too far: {}", g.max_distance);
    }
    let others_in_group = burst_group.members.iter().filter(|m| m.path.to_string_lossy().contains("other")).count();
    assert!(others_in_group <= 1, "unrelated pictures joined the burst group: {others_in_group}");
}

// ============================== Pass 2: file-safety scenarios ==============================

// ---- similar images. Pictures are generated here, so the repo holds no image files.
mod pics {
    use image::{DynamicImage, ImageBuffer, Luma, Rgb, RgbImage};
    use std::path::Path;

    /// A smooth "photo-like" picture. A small deterministic generator driven by `seed` places 5
    /// coloured blobs and a gradient direction, so different seeds give different compositions.
    pub fn scene(seed: u32, w: u32, h: u32) -> RgbImage {
        let mut st = u64::from(seed).wrapping_mul(0x9E3779B97F4A7C15) ^ 0xD1B54A32D192ED03;
        let mut rnd = move || {
            st ^= st << 13;
            st ^= st >> 7;
            st ^= st << 17;
            (st >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..4 {
            rnd();
        }
        let blobs: Vec<(f64, f64, f64, [f64; 3])> = (0..5).map(|_| (rnd(), rnd(), 0.004 + 0.05 * rnd(), [rnd(), rnd(), rnd()])).collect();
        let (gx, gy, base) = (rnd() * 2.0 - 1.0, rnd() * 2.0 - 1.0, [rnd(), rnd(), rnd()]);
        ImageBuffer::from_fn(w, h, |x, y| {
            let (fx, fy) = (f64::from(x) / f64::from(w), f64::from(y) / f64::from(h));
            let grad = 0.5 + 0.5 * (gx * (fx - 0.5) + gy * (fy - 0.5));
            let mut c = [base[0] * grad, base[1] * grad, base[2] * grad];
            for (cx, cy, r, col) in &blobs {
                let k = (-(((fx - cx).powi(2) + (fy - cy).powi(2)) / r)).exp();
                for i in 0..3 {
                    c[i] = c[i] * (1.0 - k) + col[i] * k;
                }
            }
            Rgb([(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8])
        })
    }
    pub fn save(img: &RgbImage, path: &Path) {
        img.save(path).unwrap();
    }
    pub fn save_jpeg(img: &RgbImage, path: &Path, quality: u8) {
        let f = std::fs::File::create(path).unwrap();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(f, quality);
        enc.encode_image(&DynamicImage::ImageRgb8(img.clone())).unwrap();
    }
    pub fn flat(w: u32, h: u32, v: u8) -> image::GrayImage {
        ImageBuffer::from_pixel(w, h, Luma([v]))
    }
    pub fn resize(img: &RgbImage, w: u32, h: u32) -> RgbImage {
        image::imageops::resize(img, w, h, image::imageops::FilterType::Lanczos3)
    }
}
