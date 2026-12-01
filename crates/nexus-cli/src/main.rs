use clap::{Parser, Subcommand};
use nexus_core::*;
use std::path::PathBuf;
use std::io::IsTerminal;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
    /// Auto-organize rules: list, create a starter file, preview, apply. Always previews first.
    Rules {
        #[command(subcommand)]
        action: RulesCmd,
        /// Rules file (default: the app's rules.json).
        #[arg(long, global = true)]
        file: Option<PathBuf>,
    },
    /// List archive batches.
    Batches { archive: PathBuf },
    /// Restore every file of a batch to its original location.
    Undo { archive: PathBuf, batch_id: String },
}

#[derive(Subcommand)]
enum RulesCmd {
    /// Show the rules and whether each is on.
    List,
    /// Write a starter rules file (all rules OFF). Refuses to overwrite an existing file.
    Init,
    /// Show what the enabled rules would move. Moves NOTHING.
    Preview,
    /// Move the files shown by `preview`. Undo with `nexus undo`.
    Apply {
        /// Required: confirms you reviewed the preview.
        #[arg(long)]
        yes: bool,
    },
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
        match nexus_core::canonicalize(p) {
            Ok(c) if c.is_dir() => ok.push(c),
            _ => {
                eprintln!("error: not a readable directory: {}", p.display());
                std::process::exit(2);
            }
        }
    }
    ok
}

fn run_rules(action: &RulesCmd, file: Option<PathBuf>, json: bool) {
    let path = file.unwrap_or_else(rules_file_path);
    match action {
        RulesCmd::Init => {
            if path.exists() {
                eprintln!("error: {} already exists; not overwriting it.", path.display());
                std::process::exit(1);
            }
            if let Err(e) = save_rules(&path, &example_rules()) {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
            println!("Wrote {}\nAll starter rules are OFF. Edit the file, set \"enabled\": true, then run `nexus rules preview`.", path.display());
        }
        RulesCmd::List => {
            let set = load_rules(&path).unwrap_or_else(|e| {
                eprintln!("error: {e}");
                std::process::exit(1);
            });
            if set.rules.is_empty() {
                println!("No rules in {} (create a starter file with `nexus rules init`).", path.display());
            }
            for r in &set.rules {
                println!("{} {}\n    {} -> {}", if r.enabled { "[on ]" } else { "[off]" }, r.name, r.watch, r.move_to);
            }
        }
        RulesCmd::Preview | RulesCmd::Apply { .. } => {
            let set = load_rules(&path).unwrap_or_else(|e| {
                eprintln!("error: {e}");
                std::process::exit(1);
            });
            let files = list_watched_files(&set);
            let plan = plan_rules(&set, &files, now_unix());
            if json {
                println!("{}", serde_json::to_string_pretty(&plan).unwrap());
                if !matches!(action, RulesCmd::Apply { .. }) {
                    return;
                }
            } else {
                println!("== Rules preview: {} files, {} ==", plan.moves.len(), human(plan.total_bytes));
                for m in &plan.moves {
                    println!("  [{}] {}\n      -> {}", m.rule, m.from.display(), m.to.display());
                }
                for s in &plan.skipped {
                    println!("  SKIPPED {}  ({})", s.path.display(), s.reason);
                }
                for e in &plan.rule_errors {
                    println!("  RULE PROBLEM: {e}");
                }
            }
            let RulesCmd::Apply { yes } = action else {
                if !json {
                    println!("\nNothing was moved. Run `nexus rules apply --yes` to move these files (nothing is deleted; undo with `nexus undo`).");
                }
                return;
            };
            if !yes {
                eprintln!("\nerror: `apply` needs --yes after you have reviewed the preview above. Nothing was moved.");
                std::process::exit(2);
            }
            if !plan.rule_errors.is_empty() {
                eprintln!("\nerror: fix the rule problems above first. Nothing was moved.");
                std::process::exit(2);
            }
            if plan.moves.is_empty() {
                println!("\nNothing to move.");
                return;
            }
            let journal = canonical_or_self(&default_archive_dir());
            match execute_rule_plan(&plan, &journal) {
                Ok(r) => {
                    println!("\nMoved {} files. Batch id: {}", r.moved, r.batch_id);
                    for f in &r.failed {
                        println!("  FAILED {}  ({})", f.path.display(), f.reason);
                    }
                    println!("Undo with: nexus undo \"{}\" {}", journal.display(), r.batch_id);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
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

/// Prints one self-updating progress line on stderr (only on a terminal and not in
/// --json mode, so piped output and scripts stay clean). Returns a stop handle.
/// Whether this terminal understands ANSI escapes. Always on macOS/Linux; on Windows only
/// inside Windows Terminal / VS Code / ConEmu, or when the user opted in with a TERM value.
fn ansi_ok() -> bool {
    if !cfg!(windows) {
        return true;
    }
    ["WT_SESSION", "ConEmuANSI", "ANSICON", "TERM_PROGRAM"].iter().any(|k| std::env::var_os(k).is_some())
        || std::env::var("TERM").map(|t| !t.is_empty()).unwrap_or(false)
}

fn start_progress(ctl: Arc<ScanControl>, enabled: bool) -> impl FnOnce() {
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let handle = if enabled {
        let (stop2, ctl2) = (Arc::clone(&stop), ctl);
        Some(std::thread::spawn(move || {
            while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
                let p = ctl2.snapshot();
                let line = match p.phase {
                    Phase::Walking => format!("Scanning folders... {} files found", p.files_found),
                    Phase::HashingQuick | Phase::HashingFull => {
                        let pct = if p.bytes_total > 0 {
                            (p.bytes_done as f64 / p.bytes_total as f64 * 100.0).min(100.0)
                        } else {
                            100.0
                        };
                        let kind = if p.phase == Phase::HashingFull { "Verifying" } else { "Checking" };
                        format!("{kind} {}/{} files, {:.0}%  (Ctrl-C to cancel)", p.done, p.total, pct)
                    }
                    _ => String::new(),
                };
                if !line.is_empty() {
                    eprint!("\r\x1b[2K{line}");
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            eprint!("\r\x1b[2K");
        }))
    } else {
        None
    };
    move || {
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

fn main() {
    let cli = Cli::parse();

    // Commands that do not scan.
    match &cli.cmd {
        Cmd::Rules { action, file } => return run_rules(action, file.clone(), cli.json),
        Cmd::Archive { root, to, yes, files } => return run_archive(root, to.clone(), *yes, files, cli.json),
        Cmd::Batches { archive } => {
            let b = list_batches(archive);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&b).unwrap());
            } else if b.is_empty() {
                println!("No batches in {}", archive.display());
            }
            for j in b {
                println!("{}  {} files{}", j.batch_id, j.files().len(), if j.undone { "  (undone)" } else { "" });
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

    // Ctrl-C asks the scan to stop cleanly (keeps work already hashed in the cache).
    let ctl = Arc::new(ScanControl::new());
    {
        let c = Arc::clone(&ctl);
        let _ = ctrlc::set_handler(move || {
            if c.is_cancelled() {
                std::process::exit(130); // second Ctrl-C: leave immediately
            }
            c.cancel();
        });
    }
    // The progress line uses a "erase line" escape. Modern Windows Terminal handles it, but the
    // old console host prints it as junk, so enable it only where it is known to work.
    let show_progress = !cli.json && std::io::stderr().is_terminal() && ansi_ok();
    let stop_progress = start_progress(Arc::clone(&ctl), show_progress);

    let t = Instant::now();
    let w = match walk_with(&roots, &ScanOptions::default(), &ctl) {
        Ok(w) => w,
        Err(_) => {
            stop_progress();
            eprintln!("Cancelled while scanning folders. Nothing was changed.");
            std::process::exit(130);
        }
    };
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
    let dupes = if need_dupes {
        match find_duplicates_with(&w.files, &mut cache, min_size, &ctl) {
            Ok(d) => Some(d),
            Err(_) => {
                stop_progress();
                let _ = cache.flush();
                eprintln!("Cancelled. Work already done was saved, so the next scan resumes quickly. Nothing was changed.");
                std::process::exit(130);
            }
        }
    } else {
        None
    };
    let hash_ms = t.elapsed().as_millis();
    stop_progress();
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
            "skipped": w.skipped,
            "duplicates": if show_dupes_now { dupes.as_ref().map(|d| serde_json::to_value(d).unwrap()) } else { None },
            "duplicate_folders": folders, "similar": similar,
            "projects": projects, "secret_name_warnings": secrets,
        });
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        return;
    }

    println!("Scanned {} files (walk {walk_ms} ms, hashing {hash_ms} ms)\n", w.files.len());
    if !w.skipped.is_empty() {
        println!("WARNING: {} folder(s) could NOT be read, so the results below may be incomplete:", w.skipped.len());
        for sk in w.skipped.iter().take(20) {
            println!("  {}  ({})", sk.path.display(), sk.reason);
        }
        if w.skipped.len() > 20 {
            println!("  ... and {} more", w.skipped.len() - 20);
        }
        println!();
    }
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
