use clap::{Parser, Subcommand};
use nexus_core::*;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "nexus", version, about = "NEXUS: workspace scanner and safe archiver (never deletes)")]
struct Cli {
    /// Emit JSON instead of text (the UI uses the same output).
    #[arg(long, global = true)]
    json: bool,
    /// Path of the SQLite hash cache.
    #[arg(long, global = true)]
    cache: Option<PathBuf>,
    /// Include system/cache duplicates (.DS_Store, *.lastUpdated, ...) in the output.
    #[arg(long, global = true)]
    show_noise: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Everything: duplicates, similar names, projects, secret-name warnings.
    Scan { paths: Vec<PathBuf> },
    /// True duplicates only (identical content, any filename).
    Dupes {
        paths: Vec<PathBuf>,
        /// Ignore files smaller than this many bytes.
        #[arg(long, default_value_t = 1)]
        min_size: u64,
    },
    /// Similar-name candidates (versions, copies, archive beside folder).
    Similar { paths: Vec<PathBuf> },
    /// Discovered projects.
    Projects { paths: Vec<PathBuf> },
    /// Suspicious filenames (names only; contents are never read).
    Secrets { paths: Vec<PathBuf> },
    /// Folders that are mostly byte-identical copies of each other.
    Folders {
        paths: Vec<PathBuf>,
        /// Minimum share of files that must match (0..1).
        #[arg(long, default_value_t = 0.8)]
        min_similarity: f64,
        /// Minimum number of matching files.
        #[arg(long, default_value_t = 3)]
        min_files: usize,
    },
    /// Preview moving files into an archive folder. Moves NOTHING unless --yes.
    Archive {
        /// Folder you scanned; files must live inside it.
        #[arg(long, required = true)]
        root: Vec<PathBuf>,
        /// Archive folder (default: <first root>/_Archive).
        #[arg(long)]
        to: Option<PathBuf>,
        /// Actually move the files after reviewing the preview.
        #[arg(long)]
        yes: bool,
        /// Files to archive (absolute paths).
        files: Vec<PathBuf>,
    },
    /// List archive batches.
    Batches { archive: PathBuf },
    /// Restore every file of a batch to its original location.
    Undo { archive: PathBuf, batch_id: String },
}

fn default_cache() -> PathBuf {
    default_cache_path()
}

fn human(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", units[i])
}

fn check_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    if paths.is_empty() {
        eprintln!("error: give at least one folder to scan (NEXUS never scans by default).");
        std::process::exit(2);
    }
    let mut ok = Vec::new();
    for p in paths {
        match p.canonicalize() {
            Ok(c) if c.is_dir() => ok.push(c),
            _ => {
                eprintln!("error: not a readable directory: {}", p.display());
                std::process::exit(2);
            }
        }
    }
    ok
}

fn show_dupes(d: &DupeReport, hide_noise: bool) {
    let groups: Vec<&DupeGroup> = d.groups.iter().filter(|g| !(hide_noise && g.noise)).collect();
    let hidden = d.groups.len() - groups.len();
    let wasted: u64 = groups.iter().map(|g| g.wasted_bytes).sum();
    println!(
        "== True duplicates: {} groups, {} reclaimable ==\n(stats: {} candidates, {} partial / {} full hashes computed, {} unreadable{})",
        groups.len(), human(wasted), d.files_considered, d.partial_hashed, d.full_hashed, d.unreadable.len(),
        if hidden > 0 { format!("; {hidden} system/cache groups hidden, use --show-noise") } else { String::new() }
    );
    for g in groups.iter().take(50) {
        println!("\n  {} each, {} copies{}", human(g.size), g.paths.len(), if g.noise { "  [noise]" } else { "" });
        for p in &g.paths {
            println!("    {}", p.display());
        }
    }
    println!();
}

fn run_archive(roots: &[PathBuf], to: Option<PathBuf>, yes: bool, files: &[PathBuf], json: bool) {
    let roots = check_paths(roots);
    let archive = to.unwrap_or_else(|| roots[0].join("_Archive"));
    let archive = canonical_or_self(&archive);
    if files.is_empty() {
        eprintln!("error: list the files to archive (absolute paths).");
        std::process::exit(2);
    }
    let plan = plan_archive(files, &roots, &archive);
    if json && !yes {
        println!("{}", serde_json::to_string_pretty(&plan).unwrap());
        return;
    }
    println!("== Archive preview: {} files, {} -> {} ==", plan.moves.len(), human(plan.total_bytes), archive.display());
    for m in &plan.moves {
        println!("  {}\n    -> {}", m.from.display(), m.to.display());
    }
    for r in &plan.rejected {
        println!("  SKIPPED {}  ({})", r.path.display(), r.reason);
    }
    if !yes {
        println!("\nNothing was moved. Re-run with --yes to move these files (nothing is deleted; undo with `nexus undo`).");
        return;
    }
    if plan.moves.is_empty() {
        println!("\nNothing to move.");
        return;
    }
    match execute_archive(&plan, &archive) {
        Ok(r) => {
            println!("\nMoved {} files. Batch id: {}", r.moved, r.batch_id);
            for f in &r.failed {
                println!("  FAILED {}  ({})", f.path.display(), f.reason);
            }
            println!("Undo with: nexus undo \"{}\" {}", archive.display(), r.batch_id);
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}

fn main() {
    let cli = Cli::parse();

    // Commands that do not scan.
    match &cli.cmd {
        Cmd::Archive { root, to, yes, files } => return run_archive(root, to.clone(), *yes, files, cli.json),
        Cmd::Batches { archive } => {
            let b = list_batches(archive);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&b).unwrap());
            } else if b.is_empty() {
                println!("No batches in {}", archive.display());
            }
            for j in b {
                println!("{}  {} files{}", j.batch_id, j.moves.len(), if j.undone { "  (undone)" } else { "" });
            }
            return;
        }
        Cmd::Undo { archive, batch_id } => {
            match undo_batch(archive, batch_id) {
                Ok(r) => {
                    println!("Restored {} files.", r.restored);
                    for f in &r.failed {
                        println!("  NOT RESTORED {}  ({}); it stays safe in the archive", f.path.display(), f.reason);
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        _ => {}
    }

    let cache_path = cli.cache.clone().unwrap_or_else(default_cache);
    let mut cache = HashCache::open(&cache_path).unwrap_or_else(|e| {
        eprintln!("warning: cache unavailable ({e}); continuing without it");
        HashCache::memory()
    });

    let (paths, min_size) = match &cli.cmd {
        Cmd::Scan { paths }
        | Cmd::Similar { paths }
        | Cmd::Projects { paths }
        | Cmd::Secrets { paths }
        | Cmd::Folders { paths, .. } => (paths.clone(), 1),
        Cmd::Dupes { paths, min_size } => (paths.clone(), *min_size),
        _ => unreachable!(),
    };
    let roots = check_paths(&paths);

    let t = Instant::now();
    let w = walk(&roots, &ScanOptions::default());
    let walk_ms = t.elapsed().as_millis();

    let is_scan = matches!(cli.cmd, Cmd::Scan { .. });
    let want = |c: &str| {
        is_scan
            || matches!(
                (&cli.cmd, c),
                (Cmd::Dupes { .. }, "dupes")
                    | (Cmd::Similar { .. }, "similar")
                    | (Cmd::Projects { .. }, "projects")
                    | (Cmd::Secrets { .. }, "secrets")
                    | (Cmd::Folders { .. }, "folders")
            )
    };

    let t = Instant::now();
    let need_dupes = want("dupes") || want("folders");
    let dupes = need_dupes.then(|| find_duplicates(&w.files, &mut cache, min_size));
    let hash_ms = t.elapsed().as_millis();
    let folders = match (&cli.cmd, &dupes) {
        (Cmd::Folders { min_similarity, min_files, .. }, Some(d)) => {
            Some(find_duplicate_folders(&w.files, d, &roots, *min_similarity, *min_files))
        }
        (Cmd::Scan { .. }, Some(d)) => Some(find_duplicate_folders(&w.files, d, &roots, 0.8, 3)),
        _ => None,
    };
    let similar = want("similar").then(|| find_similar(&w.files));
    let projects = want("projects").then(|| find_projects(&w.files, &w.git_roots));
    let secrets = want("secrets").then(|| find_secret_names(&w.files));
    if let Err(e) = cache.flush() {
        eprintln!("warning: could not save cache: {e}");
    }
    let show_dupes_now = want("dupes");

    if cli.json {
        let v = serde_json::json!({
            "files_scanned": w.files.len(),
            "duplicates": if show_dupes_now { dupes.as_ref().map(|d| serde_json::to_value(d).unwrap()) } else { None },
            "duplicate_folders": folders, "similar": similar,
            "projects": projects, "secret_name_warnings": secrets,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        return;
    }

    println!("Scanned {} files (walk {walk_ms} ms, hashing {hash_ms} ms)\n", w.files.len());
    if let (true, Some(d)) = (show_dupes_now, &dupes) {
        show_dupes(d, !cli.show_noise);
    }
    if let Some(f) = folders {
        println!("== Duplicate folders: {} pairs ==", f.len());
        for p in f.iter().take(30) {
            println!(
                "\n  {:.0}% identical, {} files match, {} shared",
                p.similarity * 100.0, p.matched_files, human(p.shared_bytes)
            );
            println!("    A ({} files): {}", p.files_a, p.a.display());
            println!("    B ({} files): {}", p.files_b, p.b.display());
        }
        println!();
    }
    if let Some(s) = similar {
        println!("== Similar-name candidates: {} (NOT confirmed; no file is assumed newest) ==", s.len());
        for g in s.iter().take(50) {
            println!("\n  [{:?}] {}", g.kind, g.base);
            for p in &g.paths {
                println!("    {}", p.display());
            }
        }
        println!();
    }
    if let Some(p) = projects {
        println!("== Projects: {} ==", p.len());
        for pr in &p {
            println!(
                "  {:<32} {:<28} git:{}  {}",
                pr.name, pr.stack.join(", "), if pr.has_git { "yes" } else { "no " }, pr.path.display()
            );
        }
        println!();
    }
    if let Some(s) = secrets {
        println!("== Suspicious filenames: {} (name-only hint; contents never read) ==", s.len());
        for w in &s {
            println!("  {}  [{}]", w.path.display(), w.reason);
        }
    }
}
