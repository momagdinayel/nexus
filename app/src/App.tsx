import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { RulesTab } from "./RulesTab";
import { ProjectsTab } from "./ProjectsTab";
import { HomeTab } from "./HomeTab";
import { QuickSearch } from "./QuickSearch";
import { ArchiveTab, CompareBox, HygieneTab, PacksBox, UpdateBox } from "./MoreTabs";
import { BackupTab, ImagesTab, ProfilesBox, SettingsBox } from "./Tools3";
import { FindArchivedTab, RebuildableTab, VerifyTab } from "./Tools4";
import { DiskMapTab, TidyTab } from "./Tools5";
import { asList, asStrings, countHidden, sanitizeScan, undoFailureNote } from "./v3";
import { ErrorBoundary } from "./ErrorBoundary";
import { useTheme } from "./useTheme";
import { moreLabel, nextShown, resetShown, visibleSlice } from "./paging";
import { MoreBar, PagedRows, useShown } from "./Paged";
import { useArchiveLabel, useInfo, useShort } from "./InfoContext";
import { fileManagerName, osName, versionLabel } from "./appInfo";
import { choiceLabel, nextChoice } from "./theme";
import { journalFiles, type ArchivePlan, type DupeGroup, type Journal, type Progress, type ScanReport } from "./types";
import { KEEP_RULES, planKeepRule, type KeepRule } from "./keepRules";
import { shortenDir, splitPath } from "./pathParts";
import { explainError } from "./errors";

type Tab = "home" | "backup" | "images" | "hygiene" | "verify" | "find" | "rebuild" | "tidy" | "diskmap" | "archive" | "dupes" | "folders" | "similar" | "projects" | "secrets" | "history" | "rules";

const human = (n: number) => {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i ? 1 : 0)} ${u[i]}`;
};

export function App() {
  const theme = useTheme();
  const short = useShort();
  const archiveLabel = useArchiveLabel();
  const info = useInfo();
  const [folders, setFolders] = useState<string[]>([]);
  const [report, setReport] = useState<ScanReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("home");
  const [query, setQuery] = useState("");
  // How many duplicate groups are drawn. Thousands at once made the window freeze for seconds.
  const [shownGroups, setShownGroups] = useState(resetShown());
  const [showNoise, setShowNoise] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [mtimes, setMtimes] = useState<Map<string, number>>(new Map()); // path -> modified time, for the dupes tab
  const [pendingRule, setPendingRule] = useState<KeepRule | "">("");
  const [ruled, setRuled] = useState<Map<string, string>>(new Map()); // group hash -> copy a RULE chose (not a manual pick)
  const [kept, setKept] = useState<Map<string, string>>(new Map()); // group hash -> copy a rule chose to keep
  const [plan, setPlan] = useState<ArchivePlan | null>(null);
  const [batches, setBatches] = useState<Journal[]>([]);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [scanning, setScanning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [rulesKey, setRulesKey] = useState(0);
  const [imagePaths, setImagePaths] = useState<string[]>([]);
  const [cmp, setCmp] = useState<[string, string] | null>(null);
  const [focusProject, setFocusProject] = useState<string | null>(null);

  // Cmd+K (macOS) / Ctrl+K (Windows, Linux) opens quick search from anywhere.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setSearchOpen((o) => !o);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // A scan the app ran by itself (a scheduled profile) is shown only when nothing is on screen yet,
  // so it can never change the results under someone who is ticking files. The window is told when
  // one finishes (it may have been open for hours), and asks again when it is brought to the front.
  const reportRef = useRef<ScanReport | null>(null);
  reportRef.current = report;
  useEffect(() => {
    const take = () => {
      if (reportRef.current) return;
      invoke<{ profile: string; at: number; report: ScanReport } | null>("scheduled_result_take")
        .then((r) => { if (r && r.report && !reportRef.current) { setReport(sanitizeScan<ScanReport>(r.report)); setNotice(`Showing the latest scheduled scan of “${r.profile}”.`); } })
        .catch(() => {});
    };
    take();
    const un = listen("nexus:scheduled", take);
    window.addEventListener("focus", take);
    return () => { un.then((f) => f()); window.removeEventListener("focus", take); };
  }, []);

  // The menu-bar item asks us to open a tab (e.g. "Review and organize").
  useEffect(() => {
    const un = listen<string>("nexus:goto", (e) => { if (e.payload === "rules") setTab("rules"); });
    return () => { un.then((f) => f()); };
  }, []);

  // Modified dates for every duplicate copy, so each row can show them. Metadata only; if it
  // fails the rows simply show no date.
  useEffect(() => {
    if (!report) { setMtimes(new Map()); return; }
    let live = true;
    const files = report.duplicates.groups.flatMap((g) => g.paths);
    invoke<{ path: string; mtime: number | null }[]>("file_times", { files, roots: report.roots })
      .then((rows) => {
        if (!live) return;
        const m = new Map<string, number>();
        asList<{ path: string; mtime: number | null }>(rows).forEach((r) => { if (typeof r.mtime === "number" && typeof r.path === "string") m.set(r.path, r.mtime); });
        setMtimes(m);
      })
      .catch(() => { if (live) setMtimes(new Map()); });
    return () => { live = false; };
  }, [report]);

  // Poll the backend while a scan runs (cheap: it only reads a few counters).
  useEffect(() => {
    if (!scanning) return;
    const id = window.setInterval(async () => {
      try { setProgress(await invoke<Progress | null>("scan_progress")); } catch { /* ignore */ }
    }, 150);
    return () => window.clearInterval(id);
  }, [scanning]);

  async function cancelScan() {
    setCancelling(true);
    try { await invoke("scan_cancel"); } catch { /* ignore */ }
  }

  async function addFolder() {
    const list = asStrings(await invoke("pick_folders"));
    if (list.length === 0) return;
    setFolders((f) => Array.from(new Set([...f, ...list])));
  }

  async function runScan(keepNotice = false, profile: string | null = null) {
    setBusy(true); setScanning(true); setCancelling(false); setProgress(null);
    setError(null); if (!keepNotice) setNotice(null); setSelected(new Set()); setKept(new Map()); setRuled(new Map()); setPendingRule(""); setPlan(null);
    try {
      setReport(sanitizeScan<ScanReport>(await (profile ? invoke("profiles_scan", { name: profile }) : invoke("scan", { paths: folders }))));
      setShownGroups(resetShown());
    } catch (e) {
      const msg = String(e);
      if (msg.includes("cancelled")) {
        setNotice("Scan cancelled. Nothing was changed, and the work already done is saved so the next scan is faster.");
      } else {
        setError(explainError(msg, "scan"));
      }
    } finally {
      setBusy(false); setScanning(false); setCancelling(false); setProgress(null);
    }
  }

  const toggle = (p: string) =>
    setSelected((s) => { const n = new Set(s); n.has(p) ? n.delete(p) : n.add(p); return n; });

  // "Keep one" for a single group: the copy the user picks stays, every other copy is ticked.
  const keepOnly = (g: DupeGroup, keep: string) =>
    setSelected((s) => { const n = new Set(s); n.delete(keep); g.paths.forEach((p) => { if (p !== keep) n.add(p); }); return n; });

  async function previewArchive() {
    if (!report) return;
    setError(null);
    try {
      setPlan(await invoke<ArchivePlan>("archive_preview", { files: [...selected], roots: report.roots }));
    } catch (e) {
      setError(explainError(e, "preview"));
    }
  }

  async function confirmArchive() {
    if (!report || !plan) return;
    setBusy(true); setError(null);
    try {
      const r = await invoke<{ batch_id: string; moved: number; failed: { path: string; reason: string }[] }>(
        "archive_execute", { files: plan.moves.map((m) => m.from), roots: report.roots });
      setNotice(`Moved ${r.moved} file(s) to ${archiveLabel}.${r.failed.length ? ` ${r.failed.length} failed.` : ""} You can undo this in History.`);
      setPlan(null); setSelected(new Set()); setKept(new Map()); setRuled(new Map());
      await runScan(true);
    } catch (e) {
      // Close the preview: its "nothing has moved yet" title is no longer true after a partial
      // failure, and it would hide the error. The selection stays; a new preview will skip any
      // file that already moved.
      setPlan(null);
      setError(explainError(e, "archive"));
    } finally {
      setBusy(false);
    }
  }

  // Never throws: a failure is shown as a message, and the old list stays.
  async function loadHistory() {
    try {
      setBatches(asList<Journal>(await invoke("archive_batches")));
    } catch (e) {
      setError(explainError(e, "undo"));
    }
  }
  async function undo(id: string) {
    setError(null);
    try {
      const r = await invoke<{ restored: number; failed: { path: string; reason: string }[] }>("archive_undo", { batchId: id });
      setNotice(`Restored ${r.restored} file(s).${r.failed.length ? ` ${undoFailureNote(asList<{ reason: string }>(r.failed))}` : ""}`);
      await loadHistory();
    } catch (e) {
      setError(explainError(e, "undo"));
    }
  }

  async function undoOne(id: string, original: string) {
    setError(null);
    try {
      const r = await invoke<{ restored: number; failed: { path: string; reason: string }[] }>("archive_undo_file", { batchId: id, original });
      setNotice(r.restored === 1 ? "Restored 1 file." : `Not restored: ${r.failed[0]?.reason ?? "unknown reason"}. The file stays safe where it is.`);
      await loadHistory();
    } catch (e) { setError(explainError(e, "undo")); }
  }

  const q = query.trim().toLowerCase();
  useEffect(() => { setShownGroups(resetShown()); }, [q, showNoise]);
  const match = (paths: string[]) => !q || paths.some((p) => p.toLowerCase().includes(q));
  const [shownFolders, setShownFolders] = useShown(q + "|" + (report?.files_scanned ?? 0));
  const [shownSimilar, setShownSimilar] = useShown(q + "|" + (report?.files_scanned ?? 0));
  const [shownSecrets, setShownSecrets] = useShown(q + "|" + (report?.files_scanned ?? 0));

  const visibleGroups = useMemo(
    () => (report?.duplicates.groups ?? []).filter((g) => (showNoise || !g.noise) && match(g.paths)),
    [report, showNoise, q], // eslint-disable-line react-hooks/exhaustive-deps
  );
  const hiddenNoise = (report?.duplicates.groups ?? []).filter((g) => g.noise).length;
  // Same set as the group count, so the two numbers always agree with what the list shows.
  const reclaimable = useMemo(
    () => visibleGroups.reduce((s, g) => s + g.wasted_bytes, 0),
    [visibleGroups],
  );

  // Safety: at least one copy of every duplicate AND similar-name group must stay. The backend validates
  // paths but knows nothing about groups, so this guard lives here. It covers ALL groups,
  // including ones not shown on this tab, because selections survive filtering.
  const lastKeeper = useMemo(() => {
    const locked = new Map<string, string>(); // path -> why it cannot be ticked
    const lists = [
      ...(report?.duplicates.groups ?? []).map((g) => g.paths),
      ...(report?.similar ?? []).map((g) => g.paths), // candidates are riskier still: never allow all of them
    ];
    for (const paths of lists) {
      const unticked = paths.filter((p) => !selected.has(p));
      if (unticked.length === 1) {
        locked.set(unticked[0], "This is the last copy kept. Untick another copy first, or leave this one.");
      }
    }
    return locked;
  }, [report, selected]);

  // Selected files that are not visible right now (a group not shown on this tab or the
  // system/cache toggle). They are still selected and would still be archived.
  const hiddenSelected = useMemo(() => {
    if (selected.size === 0) return 0;
    const shown = new Set<string>();
    visibleGroups.forEach((g) => g.paths.forEach((p) => shown.add(p)));
    (report?.similar ?? []).filter((g) => match(g.paths)).forEach((g) => g.paths.forEach((p) => shown.add(p)));
    // Pictures picked on the Pictures tab are on screen while that tab is open.
    if (tab === "images") imagePaths.forEach((p) => shown.add(p));
    return countHidden(selected, shown);
  }, [selected, visibleGroups, report, q, tab, imagePaths]); // eslint-disable-line react-hooks/exhaustive-deps

  // A group the user has ticked by hand is theirs: rules never touch it. Ticks a rule made
  // itself are re-decidable, so switching rules works without pressing Clear first.
  const ruleOwned = (g: DupeGroup) => {
    const k = ruled.get(g.hash);
    return k !== undefined && g.paths.every((p) => selected.has(p) === (p !== k));
  };
  const handEdited = (g: DupeGroup) => g.paths.some((p) => selected.has(p)) && !ruleOwned(g);

  // What the pending rule WOULD do. Nothing is ticked until the user presses Apply.
  const rulePreview = useMemo(() => {
    if (!report || !pendingRule) return null;
    const open = visibleGroups.filter((g) => !handEdited(g));
    const { keepers, skipped } = planKeepRule(pendingRule, open, { mtimes, projects: report.projects });
    let copies = 0;
    open.forEach((g) => { if (keepers.has(g.hash)) copies += g.paths.length - 1; });
    return { keepers, skipped, copies, protectedGroups: visibleGroups.length - open.length };
  }, [report, pendingRule, visibleGroups, selected, ruled, mtimes]); // eslint-disable-line react-hooks/exhaustive-deps

  function applyKeepRule() {
    if (!rulePreview || !pendingRule) return;
    const { keepers } = rulePreview;
    setKept((m) => { const n = new Map(m); keepers.forEach((v, k) => n.set(k, v)); return n; });
    setRuled((m) => { const n = new Map(m); keepers.forEach((v, k) => n.set(k, v)); return n; });
    setSelected((s) => {
      const n = new Set(s);
      for (const g of visibleGroups) {
        const keep = keepers.get(g.hash);
        if (!keep) continue;
        g.paths.forEach((p) => { if (p === keep) n.delete(p); else n.add(p); });
      }
      return n;
    });
    const label = KEEP_RULES.find((r) => r.id === pendingRule)!.label.toLowerCase();
    setNotice(`Applied “${label}”: ${rulePreview.copies} copy(ies) ticked in ${keepers.size} group(s). Review them, then use Preview archive.`);
    setPendingRule("");
  }

  const pick = (t: Tab) => { setTab(t); if (t === "history") loadHistory(); };

  return (
    <div className="app">
      <header>
        <h1>NEXUS</h1>
        <span className="badge">never deletes</span>
        <span className="spacer" />
        <button className="ghost" onClick={() => setSearchOpen(true)} aria-label="Quick search" title="Quick search (Cmd+K or Ctrl+K)">
          Search <kbd>{info.os === "macos" ? "⌘K" : "Ctrl+K"}</kbd>
        </button>
        <button
          className="ghost theme-btn"
          onClick={theme.cycle}
          aria-label={`Theme: ${choiceLabel(theme.choice)}. Switch to ${choiceLabel(nextChoice(theme.choice))}.`}
          title={`Theme: ${choiceLabel(theme.choice)} (click for ${choiceLabel(nextChoice(theme.choice))})`}
        >
          <span className={`swatch ${theme.choice}`} aria-hidden="true" />
          {choiceLabel(theme.choice)}
        </button>
      </header>

      <section className="panel">
        <div className="row">
          <button onClick={addFolder} disabled={busy}>Add folder…</button>
          <button className="primary" onClick={() => runScan()} disabled={busy || folders.length === 0}>
            {scanning ? "Scanning…" : busy ? "Working…" : "Scan"}
          </button>
          {scanning && (
            <button className="danger" onClick={cancelScan} disabled={cancelling}>
              {cancelling ? "Cancelling…" : "Cancel"}
            </button>
          )}
          <button className="ghost" onClick={() => pick("rules")}>Rules</button>
          <button className="ghost" onClick={() => pick("history")}>History</button>
        </div>
        {folders.length === 0 ? (
          <p className="muted">NEXUS scans only folders you choose. Nothing is scanned by default.</p>
        ) : (
          <ul className="chips">
            {folders.map((f) => (
              <li key={f}>
                {short(f)}
                <button className="x" aria-label={`Remove ${f}`} onClick={() => setFolders(folders.filter((x) => x !== f))}>×</button>
              </li>
            ))}
          </ul>
        )}
        {scanning && <ProgressBar p={progress} cancelling={cancelling} />}
        <ProfilesBox currentFolders={folders} busy={busy} onScan={(n) => runScan(false, n)} />
        {error && <p className="error" role="alert">{error}</p>}
        {notice && <p className="ok" role="status">{notice}</p>}
      </section>

      {(
        <>
          {report && tab !== "home" && (
            <section className="summary" aria-label="Scan summary">
              <h2 className="summary-h">
                {reclaimable > 0
                  ? <><span className="summary-n">{human(reclaimable)}</span> is taken up by duplicate copies</>
                  : "No duplicate copies found"}
              </h2>
              <p className="summary-p">
                {reclaimable > 0
                  ? `${visibleGroups.length} group${visibleGroups.length === 1 ? "" : "s"} of identical files. `
                  : "No true duplicates in the groups shown. "}
                Nothing is deleted: files move to <span className="mono">{archiveLabel}</span> and every move can be undone in History.
              </p>
              <p className="summary-meta">
                Scanned {report.files_scanned.toLocaleString()} files in {(report.walk_ms + report.hash_ms).toLocaleString()} ms
              </p>
              {report.skipped.length > 0 && (
                <div className="skipped" role="alert">
                  <strong>{report.skipped.length} folder{report.skipped.length === 1 ? "" : "s"} could not be read</strong>, so these results may be incomplete.
                  <details>
                    <summary>Show which</summary>
                    {report.skipped.slice(0, 20).map((k) => (
                      <div key={k.path} className="mono path" title={`${k.path}: ${k.reason}`}>{short(k.path)}</div>
                    ))}
                    {report.skipped.length > 20 && <div className="muted">…and {report.skipped.length - 20} more</div>}
                  </details>
                </div>
              )}
            </section>
          )}

          <nav className="tabs" aria-label="Sections">
            <TabBtn id="home" tab={tab} set={pick}>Home</TabBtn>
            {report && <>
              <TabBtn id="dupes" tab={tab} set={pick} n={visibleGroups.length}>True duplicates</TabBtn>
              <TabBtn id="folders" tab={tab} set={pick} n={report.duplicate_folders.length}>Duplicate folders</TabBtn>
              <TabBtn id="similar" tab={tab} set={pick} n={report.similar.length}>Similar names</TabBtn>
              <TabBtn id="projects" tab={tab} set={pick} n={report.projects.length}>Projects</TabBtn>
              <TabBtn id="secrets" tab={tab} set={pick} n={report.secret_name_warnings.length}>Sensitive names</TabBtn>
            </>}
            {report && <TabBtn id="hygiene" tab={tab} set={pick}>Git check</TabBtn>}
            {report && <TabBtn id="backup" tab={tab} set={pick}>Only here?</TabBtn>}
            {report && <TabBtn id="images" tab={tab} set={pick}>Pictures</TabBtn>}
            {report && <TabBtn id="rebuild" tab={tab} set={pick}>Rebuildable</TabBtn>}
            {report && <TabBtn id="tidy" tab={tab} set={pick}>Tidy up</TabBtn>}
            {report && <TabBtn id="diskmap" tab={tab} set={pick}>Disk map</TabBtn>}
            <TabBtn id="verify" tab={tab} set={pick}>Verify a copy</TabBtn>
            <TabBtn id="find" tab={tab} set={pick}>Find archived</TabBtn>
            <TabBtn id="rules" tab={tab} set={pick}>Rules</TabBtn>
            <TabBtn id="archive" tab={tab} set={pick}>Archive</TabBtn>
            <TabBtn id="history" tab={tab} set={pick} n={batches.length}>History</TabBtn>
            <input className="search" placeholder="Filter by path…" aria-label="Filter results by path" value={query} onChange={(e) => setQuery(e.target.value)} />
          </nav>

          <main>
            <ErrorBoundary label="this tab">
            {tab === "home" && <HomeTab report={report} hasFolders={folders.length > 0} onGo={pick} onRulesChanged={() => invoke("monitor_refresh").catch(() => {})} refreshKey={`${batches.length}:${report ? report.files_scanned : "-"}:${notice ?? ""}`} />}

            {report && tab === "dupes" && (
              <>
                <div className="row between">
                  <p className="muted">Files with identical content, whatever they are named. Tick the copies you want to archive; at least one copy of each always stays.</p>
                  <label className="toggle">
                    <input type="checkbox" checked={showNoise} onChange={(e) => setShowNoise(e.target.checked)} />
                    Show system/cache files{hiddenNoise > 0 && !showNoise ? ` (${hiddenNoise} hidden)` : ""}
                  </label>
                </div>
                {visibleGroups.length > 0 && (
                  <div className="keeprule">
                    <div className="row">
                      <label htmlFor="keep-rule" className="muted">
                        Choose which copy to keep in the {visibleGroups.length} group{visibleGroups.length === 1 ? "" : "s"} shown:
                      </label>
                      <select id="keep-rule" value={pendingRule} onChange={(e) => setPendingRule(e.target.value as KeepRule | "")}>
                        <option value="">Pick a rule…</option>
                        {KEEP_RULES.map((r) => <option key={r.id} value={r.id}>{r.label}</option>)}
                      </select>
                    </div>
                    {pendingRule && rulePreview && (
                      <div className="rule-summary" role="status">
                        <p>
                          {KEEP_RULES.find((r) => r.id === pendingRule)!.hint}
                        </p>
                        <p>
                          <strong>{rulePreview.copies} copy(ies)</strong> would be ticked in {rulePreview.keepers.size} of {visibleGroups.length} group(s).
                          {rulePreview.skipped > 0 && ` ${rulePreview.skipped} group(s) have no clear winner and stay for you to decide.`}
                          {rulePreview.protectedGroups > 0 && ` ${rulePreview.protectedGroups} group(s) already have your ticks and stay as they are.`}
                          {pendingRule === "oldest" && mtimes.size === 0 && " Modified dates are not available yet, so nothing can be decided."}
                        </p>
                        <div className="row">
                          <button className="primary" onClick={applyKeepRule} disabled={rulePreview.keepers.size === 0}>Apply rule</button>
                          <button onClick={() => setPendingRule("")}>Cancel</button>
                        </div>
                      </div>
                    )}
                  </div>
                )}
                {visibleGroups.length === 0 && (
                  <p className="muted empty">
                    {(report?.duplicates.groups.length ?? 0) === 0
                      ? "No duplicate files found in the folders you scanned. Nothing to clean up here."
                      : q
                        ? "No duplicate groups match this filter. Clear the filter to see them again."
                        : `Only system/cache duplicates were found (${hiddenNoise} hidden). Turn on “Show system/cache files” to see them.`}
                  </p>
                )}
                {visibleSlice(visibleGroups, shownGroups).map((g) => (
                  <div className="card" key={g.hash}>
                    <div className="card-h">
                      {human(g.size)} × {g.paths.length} copies <span className="muted">· {human(g.wasted_bytes)} reclaimable</span>
                      {g.noise && <span className="tag">system/cache</span>}
                    </div>
                    <PagedRows items={g.paths} resetKey={g.hash + "|" + g.paths.length} render={(p) => (
                      <PathRow key={p} p={p} checked={selected.has(p)} onToggle={() => toggle(p)}
                        lockedReason={lastKeeper.get(p)} keep={kept.get(g.hash) === p} mtime={mtimes.get(p)}
                        onKeep={selected.has(p) || kept.get(g.hash) !== p ? () => { keepOnly(g, p); setKept((m) => new Map(m).set(g.hash, p)); } : undefined} />
                    )} />
                  </div>
                ))}
                {moreLabel(shownGroups, visibleGroups.length) && (
                  <div className="more row between">
                    <span className="muted">{moreLabel(shownGroups, visibleGroups.length)}. Ticks, rules and the filter still apply to all {visibleGroups.length.toLocaleString()}.</span>
                    <span className="row">
                      <button onClick={() => setShownGroups((n) => nextShown(n, visibleGroups.length))}>Show {Math.min(100, visibleGroups.length - shownGroups).toLocaleString()} more</button>
                      <button onClick={() => setShownGroups(visibleGroups.length)}>Show all</button>
                    </span>
                  </div>
                )}
              </>
            )}

            {report && tab === "folders" && (
              <>
                <p className="muted">Folders whose files are mostly byte-identical copies of each other (any filename). Open both and decide which to keep.</p>
                {visibleSlice(report.duplicate_folders.filter((f) => match([f.a, f.b])), shownFolders).map((f) => (
                  <div className="card" key={f.a + f.b}>
                    <div className="card-h">
                      {(f.similarity * 100).toFixed(0)}% identical <span className="muted">· {f.matched_files} files match · {human(f.shared_bytes)} shared</span>
                    </div>
                    <PathRow p={f.a} note={`${f.files_a} files`} />
                    <PathRow p={f.b} note={`${f.files_b} files`} />
                  </div>
                ))}
                <MoreBar shown={shownFolders} total={report.duplicate_folders.filter((f) => match([f.a, f.b])).length} setShown={setShownFolders} />
                {report.duplicate_folders.length === 0 && <p className="muted">No mirrored folders found.</p>}
              </>
            )}

            {report && tab === "similar" && (
              <>
                <p className="muted">Candidates only. NEXUS does not decide which file is newest or correct.</p>
                {visibleSlice(report.similar.filter((g) => match(g.paths)), shownSimilar).map((g, i) => (
                  <div className="card" key={i}>
                    <div className="card-h">{g.base} <span className="tag">{g.kind === "VersionedName" ? "versions / copies" : "archive beside folder"}</span></div>
                    {g.paths.map((p) => <PathRow key={p} p={p} checked={selected.has(p)} lockedReason={lastKeeper.get(p)} onToggle={g.kind === "VersionedName" || p.endsWith(".zip") ? () => toggle(p) : undefined} />)}
                    {g.kind === "VersionedName" && g.paths.length >= 2 && (
                      <button className="linklike" onClick={() => setCmp([g.paths[0], g.paths[1]])}>Compare the first two</button>
                    )}
                  </div>
                ))}
                <MoreBar shown={shownSimilar} total={report.similar.filter((g) => match(g.paths)).length} setShown={setShownSimilar} note="Ticks and the filter still apply to all of them." />
                {cmp && <CompareBox a={cmp[0]} b={cmp[1]} onClose={() => setCmp(null)} />}
              </>
            )}

            {report && tab === "projects" && <ProjectsTab projects={report.projects} repeated={report.repeated_projects} match={match} focus={focusProject} />}

            {report && tab === "secrets" && (
              <>
                <p className="muted">Filename hints only. File contents are never read, so this is a hint, not a guarantee.</p>
                {visibleSlice(report.secret_name_warnings.filter((s) => match([s.path])), shownSecrets).map((s) => (
                  <div className="row-item" key={s.path}><PathRow p={s.path} /><span className="tag">{s.reason}</span></div>
                ))}
                <MoreBar shown={shownSecrets} total={report.secret_name_warnings.filter((s) => match([s.path])).length} setShown={setShownSecrets} />
              </>
            )}

            {tab === "hygiene" && report && <HygieneTab />}
            {tab === "backup" && report && <BackupTab />}
            {tab === "images" && report && <ImagesTab selected={selected} toggle={toggle} onArchive={previewArchive} onShown={setImagePaths} />}
            {tab === "rebuild" && report && <RebuildableTab />}
            {tab === "tidy" && report && <TidyTab />}
            {tab === "diskmap" && report && <DiskMapTab />}
            {tab === "verify" && <VerifyTab />}
            {tab === "find" && <FindArchivedTab onRestored={loadHistory} />}
            {tab === "archive" && <ArchiveTab onUndo={undo} />}
            {tab === "rules" && <><PacksBox onAdded={() => setRulesKey((k) => k + 1)} /><RulesTab key={rulesKey} onChanged={loadHistory} /><SettingsBox /></>}

            {tab === "history" && (
              <>
                <p className="muted">Everything NEXUS moved is in <span className="mono">{archiveLabel}</span>. Undo puts files back exactly where they were and never overwrites anything.</p>
                {batches.length === 0 && <p className="muted">Nothing archived yet.</p>}
                {batches.map((b) => {
                  const files = journalFiles(b);
                  return (
                    <div className="card" key={b.batch_id}>
                      <div className="card-h">
                        {new Date(b.created_at * 1000).toLocaleString()} <span className="muted">· {files.length} file(s){b.label ? ` · ${b.label}` : ""}</span>
                        {b.undone ? <span className="tag">undone</span> : <button className="link" onClick={() => undo(b.batch_id)}>Undo</button>}
                      </div>
                      {files.slice(0, 5).map((m) => (
                        <div className="row-item" key={m.from}>
                          <span className="mono path" title={m.from}>{short(m.from)}</span>
                          {!b.undone && b.moves.some((x) => x.from === m.from) && <button className="linklike" onClick={() => undoOne(b.batch_id, m.from)}>Restore this file</button>}
                        </div>
                      ))}
                      {files.length > 5 && <div className="muted">…and {files.length - 5} more</div>}
                    </div>
                  );
                })}
              </>
            )}
            </ErrorBoundary>
          </main>
        </>
      )}

      <footer className="about">
        NEXUS {versionLabel(info)}{info.os ? ` · ${osName(info.os)}` : ""} · local only; the only network use is the update button · <UpdateBox />
      </footer>

      <ErrorBoundary label="search"><QuickSearch open={searchOpen} onClose={() => setSearchOpen(false)}
        onOpenProject={(p) => { setFocusProject(p); setQuery(""); setTab("projects"); }} /></ErrorBoundary>

      {selected.size > 0 && !plan && (
        <div className="bar">
          <div className="bar-text">
            <span role="status">
              {selected.size} file(s) selected
              {hiddenSelected > 0 && <span className="warn"> · {hiddenSelected} not shown on this tab</span>}
            </span>
            <span className="bar-note">Moves to {archiveLabel}. Nothing is deleted; undo anytime.</span>
          </div>
          <button onClick={() => { setSelected(new Set()); setKept(new Map()); setRuled(new Map()); }}>Clear</button>
          <button className="primary" onClick={previewArchive}>Preview archive…</button>
        </div>
      )}

      {plan && (
        <PreviewModal onClose={() => { if (!busy) setPlan(null); }}>
          <h2>Preview: nothing has moved yet</h2>
          <p className="muted">{plan.moves.length} file(s), {human(plan.total_bytes)} will be moved to <span className="mono">{archiveLabel}</span>. Nothing is deleted, and you can undo this.</p>
          <div className="scroll">
            {plan.moves.map((m) => <div key={m.from} className="mono path" title={m.from}>{short(m.from)}</div>)}
            {plan.rejected.map((r) => <div key={r.path} className="mono path warn" title={r.path}>Skipped {short(r.path)}: {r.reason}</div>)}
          </div>
          <div className="row end">
            <button onClick={() => setPlan(null)} disabled={busy}>Cancel</button>
            <button className="primary" disabled={busy || plan.moves.length === 0} onClick={confirmArchive}>
              {busy ? "Moving…" : `Move ${plan.moves.length} file(s)`}
            </button>
          </div>
        </PreviewModal>
      )}
    </div>
  );
}

// Dialog shell: Esc closes, focus moves inside on open and returns to the opener on close,
// and Tab stays within the dialog.
function PreviewModal(props: { onClose: () => void; children: React.ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const onClose = useRef(props.onClose);
  onClose.current = props.onClose;
  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    const box = ref.current;
    const focusables = () =>
      Array.from(box?.querySelectorAll<HTMLElement>("button:not(:disabled), [href], input, [tabindex]:not([tabindex='-1'])") ?? []);
    (focusables().find((el) => el.classList.contains("primary")) ?? box)?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") { e.preventDefault(); onClose.current(); return; }
      if (e.key !== "Tab") return;
      const f = focusables();
      if (f.length === 0) { e.preventDefault(); return; }
      const first = f[0], last = f[f.length - 1];
      if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
    };
    document.addEventListener("keydown", onKey);
    return () => { document.removeEventListener("keydown", onKey); opener?.focus?.(); };
  }, []);
  return (
    <div className="modal-bg" role="dialog" aria-modal="true" aria-label="Archive preview">
      <div className="modal" ref={ref} tabIndex={-1}>{props.children}</div>
    </div>
  );
}

function TabBtn(props: { id: Tab; tab: Tab; set: (t: Tab) => void; n?: number; children: React.ReactNode }) {
  return (
    <button className={props.tab === props.id ? "tab active" : "tab"} aria-current={props.tab === props.id ? "page" : undefined} onClick={() => props.set(props.id)}>
      {props.children}{props.n !== undefined && <> <span className="count">{props.n}</span></>}
    </button>
  );
}
const fmtDate = (secs: number) =>
  new Date(secs * 1000).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" });

function PathRow(props: { p: string; checked?: boolean; onToggle?: () => void; note?: string; lockedReason?: string; keep?: boolean; onKeep?: () => void; mtime?: number }) {
  const short = useShort();
  const { os } = useInfo();
  const { name, dir } = splitPath(short(props.p));
  return (
    <div className="prow">
      {props.onToggle && (
        <input
          type="checkbox"
          checked={!!props.checked}
          onChange={props.onToggle}
          disabled={!!props.lockedReason}
          title={props.lockedReason}
          aria-label={props.lockedReason ? `${props.p} (kept: ${props.lockedReason})` : `Select ${props.p}`}
        />
      )}
      <div className="pinfo" title={props.p}>
        <div className="pname">{name}</div>
        {dir && <div className="pdir mono">{shortenDir(dir)}</div>}
      </div>
      {props.keep && <span className="tag keep">Keep</span>}
      {props.mtime !== undefined && <span className="muted pdate" title="Last modified">{fmtDate(props.mtime)}</span>}
      {props.note && <span className="muted">{props.note}</span>}
      {props.onKeep && !props.keep && <button className="link" onClick={props.onKeep}>Keep this one</button>}
      <button className="link" title={`Show in ${fileManagerName(os)}`} onClick={() => invoke("reveal_in_finder", { path: props.p }).catch(() => {})}>Reveal</button>
    </div>
  );
}

// ETA from the current phase only (not the whole scan), and only once it is trustworthy:
// the phase must have run a moment and read a meaningful share of its bytes.
function useEta(p: Progress | null): string {
  const mark = useRef<{ phase: string; t: number; bytes: number } | null>(null);
  if (!p || (p.phase !== "hashing_quick" && p.phase !== "hashing_full") || p.bytes_total === 0) {
    mark.current = null;
    return "";
  }
  if (!mark.current || mark.current.phase !== p.phase || p.bytes_done < mark.current.bytes) {
    mark.current = { phase: p.phase, t: Date.now(), bytes: p.bytes_done };
    return "";
  }
  const secs = (Date.now() - mark.current.t) / 1000;
  const read = p.bytes_done - mark.current.bytes;
  const share = p.bytes_done / p.bytes_total;
  if (secs < 2 || read <= 0 || share < 0.05) return "";
  const left = (p.bytes_total - p.bytes_done) / (read / secs);
  if (!isFinite(left) || left < 3) return "";
  return left < 90 ? ` · about ${Math.round(left)}s left` : ` · about ${Math.round(left / 60)} min left`;
}

function ProgressBar({ p, cancelling }: { p: Progress | null; cancelling: boolean }) {
  const etaText = useEta(p);
  let label = "Starting…";
  let pct: number | null = null; // null = indeterminate
  if (p) {
    if (p.phase === "walking") {
      label = `Looking through folders… ${p.files_found.toLocaleString()} files found`;
    } else if (p.phase === "hashing_quick" || p.phase === "hashing_full") {
      pct = p.bytes_total > 0 ? Math.min(100, (p.bytes_done / p.bytes_total) * 100) : 100;
      const what = p.phase === "hashing_quick" ? "Comparing files" : "Verifying identical content";
      label = `${what}: ${p.done.toLocaleString()} of ${p.total.toLocaleString()} files${etaText}`;
    } else if (p.phase === "analyzing") {
      label = "Finishing up…";
    }
  }
  if (cancelling) label = "Stopping… (saving the work already done)";
  return (
    <div className="progress" role="status" aria-live="polite">
      <div className="progress-label">{label}</div>
      <div
        className="progress-track"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={pct === null ? undefined : Math.round(pct)}
      >
        <div className={pct === null ? "progress-fill indeterminate" : "progress-fill"} style={pct === null ? undefined : { width: `${pct}%` }} />
      </div>
    </div>
  );
}
