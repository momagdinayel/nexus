import { useEffect, useState } from "react";
import { t, tb, tp } from "./i18n";
import { invoke } from "@tauri-apps/api/core";
import { useInfo, useShort } from "./InfoContext";
import { fileManagerName } from "./appInfo";
import { agoLabel } from "./hub";
import { archiveLine, cleanSummary, recentProjects, rulesLine, sanitizeHome, type HomeSummary } from "./home";
import { cleanOldReport, type OldReport } from "./tools";
import { changeLines, diskLine, type Hit, type PinView } from "./everyday";
import { humanBytes } from "./home";
import type { ScanReport } from "./types";
import { asList } from "./checks";

type Go = "rules" | "history" | "projects" | "dupes" | "hygiene" | "archive" | "old";
const msg = (e: unknown) => tb(String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, ""));
const nameOf = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p;

export function HomeTab({ report, hasFolders, onGo, refreshKey, onRulesChanged }: {
  report: ScanReport | null; hasFolders: boolean; onGo: (t: Go) => void; refreshKey: unknown; onRulesChanged: () => void;
}) {
  const short = useShort();
  const { os } = useInfo();
  const [home, setHome] = useState<HomeSummary | null>(null);
  const [failed, setFailed] = useState(false);
  const [revealErr, setRevealErr] = useState<string | null>(null);
  const [recent, setRecent] = useState<Hit[]>([]);
  const [pins, setPins] = useState<PinView[]>([]);
  const [pinErr, setPinErr] = useState<string | null>(null);
  const [old, setOld] = useState<OldReport | null | "loading">("loading");
  const now = Math.floor(Date.now() / 1000);

  // Reloaded whenever this tab opens or something that changes the numbers happened.
  useEffect(() => {
    let live = true;
    invoke("home_summary")
      .then((raw) => { if (!live) return; const h = sanitizeHome(raw); setHome(h); setFailed(h === null); })
      .catch(() => { if (live) setFailed(true); });
    invoke("pins_get").then((p) => live && setPins(asList<PinView>(p))).catch(() => {});
    if (report) invoke("recent", { days: 7 }).then((r) => live && setRecent(asList<Hit>(r).slice(0, 8))).catch(() => live && setRecent([]));
    else setRecent([]);
    if (report) {
      setOld("loading");
      invoke("old_files_find", { minMb: 100, minDays: 365 }).then((r) => live && setOld(cleanOldReport(r))).catch(() => live && setOld(null));
    }
    return () => { live = false; };
  }, [refreshKey, report]);

  const clean = report ? cleanSummary(report.duplicates.groups, old === "loading" ? null : old) : null;
  const rules = home ? rulesLine(home) : null;
  const projects = report ? recentProjects(report.projects, 5) : [];
  const wasted = report ? report.duplicates.groups.filter((g) => !g.noise).reduce((s, g) => s + g.wasted_bytes, 0) : 0;
  const disk = report ? diskLine(report.disk) : null;
  const changes = report ? changeLines(report.changes, now) : [];

  async function pinPick() {
    setPinErr(null);
    try { setPins(asList<PinView>(await invoke("pins_add_pick"))); } catch (e) { setPinErr(msg(e)); }
  }
  async function pinOpen(p: PinView) {
    setPinErr(null);
    try { await invoke("pins_open", { path: p.path }); } catch (e) { setPinErr(msg(e)); }
  }
  async function pinRemove(p: PinView) {
    try { setPins(asList<PinView>(await invoke("pins_remove", { path: p.path }))); } catch (e) { setPinErr(msg(e)); }
  }
  async function tidy() {
    try { await invoke("downloads_tidyup_add"); onRulesChanged(); onGo("rules"); } catch (e) { setPinErr(msg(e)); }
  }

  return (
    <div className="home">
      <section className="clean-card" aria-labelledby="home-clean">
        <h2 id="home-clean">{t("What you can clean")}</h2>
        {!report && <p>{hasFolders ? t("Press Scan. NEXUS will look and tell you what is safe to tidy up.") : t("Start here: press “Add folder…”, choose a folder such as Downloads, then press Scan.")}</p>}
        {report && old === "loading" && <p className="muted">{t("Looking…")}</p>}
        {report && old !== "loading" && clean && clean.rows.length === 0 && <p>{t("Nothing obvious to clean. Your folders look tidy.")}</p>}
        {report && clean && clean.rows.length > 0 && (
          <>
            <p className="clean-total">{t("You could free up to {size}", { size: humanBytes(clean.total) })}</p>
            <ul className="clean-rows">
              {clean.rows.map((r) => (
                <li key={r.id}>
                  <span>{r.id === "dupes"
                    ? t("{size} in duplicate copies ({groups})", { size: humanBytes(r.bytes), groups: tp("{n} group|{n} groups", r.count) })
                    : t("{size} in big files nobody touched for a year ({files})", { size: humanBytes(r.bytes), files: tp("{n} file|{n} files", r.count) })}</span>
                  <button className="primary" onClick={() => onGo(r.id)}>{t("Review")}</button>
                </li>
              ))}
            </ul>
            <p className="muted">{t("Nothing is deleted. You look first, and everything can be undone.")}</p>
          </>
        )}
      </section>

      <section aria-labelledby="home-attn">
        <h2 id="home-attn">{t("Needs your attention")}</h2>
        {failed && <p className="warn" role="alert">{t("Could not read the archive summary. Your files are not affected.")}</p>}
        {!home && !failed && <p className="muted">{t("Loading…")}</p>}
        {disk && <p className={disk.level === "critical" ? "disk-critical" : disk.level === "low" ? "disk-low" : "muted"}>{disk.text}{" "}
          {(disk.level === "low" || disk.level === "critical") && report && report.biggest_folders.length > 0 &&
            <span className="muted">{t("Biggest: {list}.", { list: report.biggest_folders.slice(0, 3).map((f) => `${nameOf(f.path)} (${humanBytes(f.bytes)})`).join(t(", ")) })}</span>}
        </p>}
        {rules && (
          <p>
            {rules.text}{" "}
            {rules.action && <button className="linklike" onClick={() => onGo("rules")}>{t("Open Rules")}</button>}
          </p>
        )}
        {home?.problems.map((p) => <p className="warn" key={p}>{tb(p)}</p>)}
        {report
          ? (wasted > 0
              ? <p>{t("The last scan found duplicate copies you could archive.")} <button className="linklike" onClick={() => onGo("dupes")}>{t("Review duplicates")}</button></p>
              : <p className="muted">{t("The last scan found no duplicate copies.")}</p>)
          : <p className="muted">{hasFolders ? t("Press Scan to look for duplicates and projects in the folders you added.") : t("Add a folder above, then Scan, to see duplicates and your projects here.")}</p>}
        {changes.map((l) => <p className="muted" key={l}>{l}</p>)}
        <p><button className="linklike" onClick={tidy}>{t("Set up Downloads tidy-up")}</button> <span className="muted">{t("(adds rules that stay off until you review them)")}</span></p>
      </section>

      <section aria-labelledby="home-pins">
        <h2 id="home-pins">{t("Pinned")}</h2>
        {pins.length === 0 && <p className="muted">{t("Pin the folders you open every day. Pin a project from its card in Projects.")}</p>}
        <ul className="pins">
          {pins.map((p) => (
            <li key={p.path}>
              <button onClick={() => pinOpen(p)} disabled={!p.exists} title={p.exists ? p.path : t("This folder was moved, renamed or is not connected.")}>
                {nameOf(p.path)}{!p.exists && ` (${t("missing")})`}
              </button>
              <button className="x" aria-label={t("Unpin {name}", { name: nameOf(p.path) })} onClick={() => pinRemove(p)}>×</button>
            </li>
          ))}
        </ul>
        <button className="linklike" onClick={pinPick}>{t("Pin a folder…")}</button>
        {pinErr && <p className="warn" role="alert">{pinErr}</p>}
      </section>

      <section aria-labelledby="home-recent">
        <h2 id="home-recent">{t("Changed in the last 7 days")}</h2>
        {!report && <p className="muted">{t("Recent files appear here after a scan.")}</p>}
        {report && recent.length === 0 && <p className="muted">{t("No files changed in the scanned folders this week.")}</p>}
        {recent.length > 0 && (
          <ul className="home-list">
            {recent.map((f) => (
              <li key={f.path}>
                <button className="linklike home-name" title={t("Show {path} in {app}", { path: f.path, app: fileManagerName(os) })}
                  onClick={() => { setRevealErr(null); invoke("reveal_known", { path: f.path }).catch((e) => setRevealErr(msg(e))); }}>{nameOf(f.path)}</button>
                <span className="mono muted home-path" title={f.path}>{short(f.path)}</span>
                <span className="muted">{agoLabel(f.mtime, now)}</span>
              </li>
            ))}
          </ul>
        )}
        {revealErr && <p className="warn" role="alert">{revealErr}</p>}
      </section>

      <section aria-labelledby="home-proj">
        <h2 id="home-proj">{t("Recently changed projects")}</h2>
        {projects.length === 0 && <p className="muted">{report ? t("No projects were found in the scanned folders.") : t("Projects appear here after a scan.")}</p>}
        {projects.length > 0 && (
          <ul className="home-list">
            {projects.map((p) => (
              <li key={p.path}>
                <span className="home-name" title={p.name}>{p.name}</span>
                <span className="mono muted home-path" title={p.path}>{short(p.path)}</span>
                <span className="muted">{agoLabel(p.last_modified, now)}</span>
              </li>
            ))}
          </ul>
        )}
        {report && report.projects.length > 0 && <>
          <button className="linklike" onClick={() => onGo("projects")}>{t("All {n} projects: open, check changes", { n: report.projects.length })}</button>{" · "}
          <button className="linklike" onClick={() => onGo("hygiene")}>{t("Uncommitted work in all projects")}</button>
        </>}
      </section>

      <section aria-labelledby="home-arch">
        <h2 id="home-arch">{t("Archive")}</h2>
        {home && <p>{archiveLine(home, now)}</p>}
        <p className="muted">{t("Nothing is ever deleted. You empty the archive yourself.")}</p>
        <div className="row">
          <button className="linklike" onClick={() => onGo("archive")}>{t("What takes the space")}</button>
          <button className="linklike" onClick={() => onGo("history")}>{t("History and undo")}</button>
          {home && home.archive.batches > 0 && (
            <button className="linklike" onClick={() => {
              setRevealErr(null);
              invoke("reveal_in_finder", { path: home.archive_dir }).catch(() => setRevealErr(t("The archive folder could not be found. It may have been moved or renamed.")));
            }}>
              {t("Show in {app}", { app: fileManagerName(os) })}
            </button>
          )}
        </div>
      </section>
    </div>
  );
}
