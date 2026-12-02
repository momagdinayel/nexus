//! Similar images: the same picture saved twice, at another size, or re-compressed.
//!
//! Method: each image is shrunk to 32x32 greyscale and a DCT-based perceptual hash (pHash, 64 bits)
//! is taken from its low frequencies. Two images whose hashes differ in only a few bits look alike
//! to a person. This is a HINT: it never claims two files are the same, and it never moves anything.
//!
//! Safety and speed:
//! - Only image files from the last scan are opened, read-only, as images (never executed).
//! - The decoder has hard limits on dimensions and memory, so a "decompression bomb" is refused.
//! - Results are remembered by (path, size, date), so a second scan decodes only new files.
//! - Hashing is parallel and cancellable; matching uses multi-index hashing so thousands of
//!   photos do not need a pairwise comparison of everything with everything.
//! - Near-flat images (a blank screenshot, a solid colour) are left out: their hash matches
//!   everything.

use crate::cache::HashCache;
use crate::control::{Cancelled, Phase, ScanControl};
use crate::walk::FileEntry;
use image::imageops::FilterType;
use image::{ImageReader, Limits};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_MAX_DISTANCE: u32 = 6;
/// Larger settings are clamped to this: beyond it "similar" stops meaning anything.
pub(crate) const MAX_ACCEPTED_DISTANCE: u32 = 24;
const MAX_FILE_BYTES: u64 = 120 * 1024 * 1024;
const MAX_DIMENSION: u32 = 20_000;
const MAX_ALLOC: u64 = 256 * 1024 * 1024;
/// Pictures decoded at the same time. Each may use up to MAX_ALLOC, so this bounds the memory
/// (4 x 256 MB = 1 GB at worst) however many CPU cores there are.
pub(crate) const MAX_PARALLEL_DECODES: usize = 4;
const MAX_IMAGES: usize = 150_000;
pub const MAX_GROUPS: usize = 300;
/// Images whose aspect ratios differ by more than this are never grouped (a crop is not a copy).
const ASPECT_TOLERANCE: f64 = 0.08;

const ST_OK: u8 = 0;
const ST_FLAT: u8 = 1;
const ST_BAD: u8 = 2;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImageMember {
    pub path: PathBuf,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub mtime: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ImageGroup {
    pub members: Vec<ImageMember>,
    /// The hashes are identical: the pictures look the same to the pixel-pattern test.
    pub looks_identical: bool,
    /// Largest hash difference between the group's first image and any other (0-64).
    pub max_distance: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct ImageReport {
    pub groups: Vec<ImageGroup>,
    pub images_checked: usize,
    /// Could not be read as an image (damaged, unsupported such as HEIC, or refused as too large).
    pub images_unreadable: usize,
    /// Photos in formats NEXUS cannot open yet (HEIC/HEIF from iPhones, camera RAW). Counted so a
    /// folder full of them never reads as "no look-alikes" without saying they were not looked at.
    pub images_unsupported: usize,
    /// Left out because they are almost one flat colour.
    pub images_flat: usize,
    pub truncated: bool,
}

/// Formats people have photos in that NEXUS cannot decode. Listed only to be counted.
fn is_unsupported_photo(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "heic" | "heif" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "raf" | "orf" | "rw2")
}

fn is_image_name(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff")
}

/// Whether a file of this size may be opened as a picture at all. Checked from the size alone.
pub(crate) fn size_allowed(len: u64) -> bool {
    len > 0 && len <= MAX_FILE_BYTES
}

/// 32x32 greyscale -> 64-bit pHash. Returns (status, hash, width, height).
fn hash_image(path: &Path) -> Hashed {
    let bad = (ST_BAD, 0, 0, 0);
    match fs::metadata(path) {
        Ok(md) if md.is_file() && size_allowed(md.len()) => {}
        _ => return bad,
    }
    let Ok(reader) = ImageReader::open(path).and_then(|r| r.with_guessed_format()) else { return bad };
    let mut reader = reader;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let Ok(img) = reader.decode() else { return bad };
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return bad;
    }
    let small = img.resize_exact(32, 32, FilterType::Triangle).to_luma8();
    let px: Vec<f64> = small.pixels().map(|p| f64::from(p.0[0])).collect();
    let mean = px.iter().sum::<f64>() / px.len() as f64;
    let var = px.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / px.len() as f64;
    if var.sqrt() < 3.0 {
        return (ST_FLAT, 0, w, h);
    }
    (ST_OK, phash(&px), w, h)
}

/// pHash of a 32x32 greyscale block (row-major, 1024 values).
pub(crate) fn phash(px: &[f64]) -> u64 {
    debug_assert_eq!(px.len(), 1024);
    // separable 2-D DCT-II, keeping only the 8x8 lowest frequencies
    let n = 32usize;
    let cos: Vec<f64> = (0..8 * n)
        .map(|i| {
            let (k, x) = (i / n, i % n);
            ((std::f64::consts::PI / n as f64) * (x as f64 + 0.5) * k as f64).cos()
        })
        .collect();
    // rows: for each row y and frequency u (0..8)
    let mut tmp = vec![0f64; n * 8];
    for y in 0..n {
        for u in 0..8 {
            let mut s = 0.0;
            for x in 0..n {
                s += px[y * n + x] * cos[u * n + x];
            }
            tmp[y * 8 + u] = s;
        }
    }
    let mut dct = [0f64; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut s = 0.0;
            for y in 0..n {
                s += tmp[y * 8 + u] * cos[v * n + y];
            }
            dct[v * 8 + u] = s;
        }
    }
    // median of everything except the DC term (overall brightness)
    let mut rest: Vec<f64> = dct[1..].to_vec();
    rest.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = (rest[rest.len() / 2 - 1] + rest[rest.len() / 2]) / 2.0;
    let mut h = 0u64;
    for (i, v) in dct.iter().enumerate() {
        if *v > median {
            h |= 1 << i;
        }
    }
    h
}

/// What decoding one image gives: (status, hash, width, height).
type Hashed = (u8, u64, u32, u32);

#[derive(Clone)]
struct Item {
    entry: FileEntry,
    hash: u64,
    w: u32,
    h: u32,
}

fn aspect_ok(a: &Item, b: &Item) -> bool {
    let (ra, rb) = (f64::from(a.w) / f64::from(a.h), f64::from(b.w) / f64::from(b.h));
    (ra - rb).abs() / ra.max(rb) <= ASPECT_TOLERANCE
}

/// Multi-index hashing: split the 64 bits into `t + 1` chunks. Two hashes within `t` bits of each
/// other must share at least one whole chunk (pigeonhole), so only items sharing a chunk are
/// compared. Exact for every `t`, and far fewer comparisons than all pairs.
struct Index {
    chunks: usize,
    tables: Vec<HashMap<u64, Vec<usize>>>,
}

fn chunk_of(hash: u64, chunk: usize, chunks: usize) -> u64 {
    let base = 64 / chunks;
    let extra = 64 % chunks;
    let start = chunk * base + chunk.min(extra);
    let len = base + usize::from(chunk < extra);
    if len >= 64 {
        hash
    } else {
        (hash >> start) & ((1u64 << len) - 1)
    }
}

impl Index {
    fn new(items: &[Item], t: u32) -> Self {
        let chunks = (t as usize + 1).clamp(1, 64);
        let mut tables = vec![HashMap::<u64, Vec<usize>>::new(); chunks];
        for (i, it) in items.iter().enumerate() {
            for (c, table) in tables.iter_mut().enumerate() {
                table.entry(chunk_of(it.hash, c, chunks)).or_default().push(i);
            }
        }
        Self { chunks, tables }
    }
    fn near(&self, items: &[Item], i: usize, t: u32) -> Vec<usize> {
        let h = items[i].hash;
        let mut out: Vec<usize> = Vec::new();
        for c in 0..self.chunks {
            if let Some(list) = self.tables[c].get(&chunk_of(h, c, self.chunks)) {
                for &j in list {
                    if j != i && (h ^ items[j].hash).count_ones() <= t {
                        out.push(j);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Find groups of look-alike images among the scan's files.
///
/// `max_distance` is how many of the 64 hash bits may differ (default 6: clearly the same picture;
/// larger values find more but are less sure).
pub fn find_similar_images(
    files: &[FileEntry],
    cache: &mut HashCache,
    max_distance: u32,
    ctl: &ScanControl,
) -> Result<ImageReport, Cancelled> {
    let t = max_distance.min(MAX_ACCEPTED_DISTANCE);
    let mut candidates: Vec<&FileEntry> = files.iter().filter(|f| is_image_name(&f.path) && f.size > 0).collect();
    let mut report = ImageReport {
        images_unsupported: files.iter().filter(|f| f.size > 0 && is_unsupported_photo(&f.path)).count(),
        ..Default::default()
    };
    if candidates.len() > MAX_IMAGES {
        candidates.truncate(MAX_IMAGES);
        report.truncated = true;
    }

    // 1. what is already remembered, and what still has to be decoded
    let mut ready: Vec<(usize, u8, u64, u32, u32)> = Vec::new();
    let mut todo: Vec<usize> = Vec::new();
    for (i, f) in candidates.iter().enumerate() {
        match cache.image_lookup(f) {
            Some(r) => ready.push((i, r.status, r.hash, r.width, r.height)),
            None => todo.push(i),
        }
    }
    let bytes: u64 = todo.iter().map(|&i| candidates[i].size).sum();
    ctl.begin_phase(Phase::Images, todo.len() as u64, bytes);

    // 2. decode and hash the new ones, in parallel
    let work = || -> Vec<Result<(usize, Hashed), Cancelled>> {
        todo.par_iter()
            .map(|&i| {
                ctl.check()?;
                let r = hash_image(&candidates[i].path);
                ctl.add_done(1);
                ctl.add_bytes(candidates[i].size);
                Ok((i, r))
            })
            .collect()
    };
    // A small dedicated pool, so memory use is bounded by MAX_PARALLEL_DECODES, not by core count.
    let fresh = match rayon::ThreadPoolBuilder::new().num_threads(MAX_PARALLEL_DECODES).build() {
        Ok(pool) => pool.install(work),
        Err(_) => work(),
    };
    let mut computed: Vec<(usize, Hashed)> = Vec::new();
    for r in fresh {
        match r {
            Ok(v) => computed.push(v),
            Err(c) => {
                // keep what was done, so the next try resumes
                for (i, (st, h, w, hh)) in &computed {
                    cache.image_record(candidates[*i], *st, *h, *w, *hh);
                }
                return Err(c);
            }
        }
    }
    for (i, (st, h, w, hh)) in &computed {
        cache.image_record(candidates[*i], *st, *h, *w, *hh);
        ready.push((*i, *st, *h, *w, *hh));
    }

    // 3. sort the results
    let mut items: Vec<Item> = Vec::new();
    for (i, st, h, w, hh) in ready {
        match st {
            ST_OK => items.push(Item { entry: candidates[i].clone(), hash: h, w, h: hh }),
            ST_FLAT => report.images_flat += 1,
            _ => report.images_unreadable += 1,
        }
    }
    report.images_checked = items.len();
    // biggest file first, so the group's first member is the best-quality copy
    items.sort_by(|a, b| b.entry.size.cmp(&a.entry.size).then(a.entry.path.cmp(&b.entry.path)));

    // 4. group: every member is within `t` bits of the group's first image (no chaining through
    //    intermediate pictures)
    let index = Index::new(&items, t);
    let mut taken = vec![false; items.len()];
    let mut groups: Vec<ImageGroup> = Vec::new();
    for seed in 0..items.len() {
        if taken[seed] {
            continue;
        }
        let near: Vec<usize> = index
            .near(&items, seed, t)
            .into_iter()
            .filter(|&j| !taken[j] && aspect_ok(&items[seed], &items[j]))
            .collect();
        if near.is_empty() {
            continue;
        }
        taken[seed] = true;
        let mut members = vec![seed];
        for j in near {
            taken[j] = true;
            members.push(j);
        }
        let max_distance = members.iter().map(|&j| (items[seed].hash ^ items[j].hash).count_ones()).max().unwrap_or(0);
        groups.push(ImageGroup {
            looks_identical: max_distance == 0,
            max_distance,
            members: members
                .into_iter()
                .map(|j| ImageMember {
                    path: items[j].entry.path.clone(),
                    size: items[j].entry.size,
                    width: items[j].w,
                    height: items[j].h,
                    mtime: items[j].entry.mtime,
                })
                .collect(),
        });
    }
    groups.sort_by(|a, b| {
        let waste = |g: &ImageGroup| g.members.iter().skip(1).fold(0u64, |s, m| s.saturating_add(m.size));
        waste(b).cmp(&waste(a)).then(a.members[0].path.cmp(&b.members[0].path))
    });
    if groups.len() > MAX_GROUPS {
        groups.truncate(MAX_GROUPS);
        report.truncated = true;
    }
    report.groups = groups;
    Ok(report)
}

/// Test-only access to the matching, so the fast index can be checked against the obvious answer.
#[doc(hidden)]
pub mod __testing {
    use super::*;

    fn fake_items(hashes: &[u64]) -> Vec<Item> {
        hashes
            .iter()
            .enumerate()
            .map(|(i, h)| Item { entry: FileEntry { path: PathBuf::from(format!("/{i}")), size: 1, mtime: 0, identity: None }, hash: *h, w: 1, h: 1 })
            .collect()
    }
    pub const MAX_ACCEPTED_DISTANCE: u32 = super::MAX_ACCEPTED_DISTANCE;
    pub const MAX_PARALLEL_DECODES: usize = super::MAX_PARALLEL_DECODES;
    pub const MAX_ALLOC: u64 = super::MAX_ALLOC;
    pub const MAX_FILE_BYTES: u64 = super::MAX_FILE_BYTES;
    pub fn size_allowed(len: u64) -> bool {
        super::size_allowed(len)
    }
    pub fn hash_of(p: &Path) -> u64 {
        hash_image(p).1
    }
    pub fn hash_status_of(p: &Path) -> u8 {
        hash_image(p).0
    }
    pub fn brute_force_pairs(hashes: &[u64], t: u32) -> Vec<(usize, usize)> {
        let mut v = Vec::new();
        for i in 0..hashes.len() {
            for j in (i + 1)..hashes.len() {
                if (hashes[i] ^ hashes[j]).count_ones() <= t {
                    v.push((i, j));
                }
            }
        }
        v
    }
    pub fn indexed_pairs(hashes: &[u64], t: u32) -> Vec<(usize, usize)> {
        let items = fake_items(hashes);
        let idx = Index::new(&items, t);
        let mut v = Vec::new();
        for i in 0..items.len() {
            for j in idx.near(&items, i, t) {
                if j > i {
                    v.push((i, j));
                }
            }
        }
        v.sort_unstable();
        v
    }
}
