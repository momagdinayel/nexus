import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useInfo, useShort } from "./InfoContext";
import { fileManagerName } from "./appInfo";
import { agoLabel } from "./hub";
import { archiveLine, recentProjects, rulesLine, type HomeSummary } from "./home";
import type { ScanReport } from "./types";

type Go = "rules" | "history" | "projects" | "dupes";

export function HomeTab({ report, hasFolders, onGo, refreshKey }: {
  report: ScanReport | null; hasFolders: boolean; onGo: (t: Go) => void; refreshKey: unknown;
}) {
  const short = useShort();
  const { os } = useInfo();
  const [home, setHome] = useState<HomeSummary | null>(null);
  const [failed, setFailed] = useState(false);
  const [revealErr, setRevealErr] = useState<string | null>(null);
  const now = Math.floor(Date.now() / 1000);

  // Reloaded whenever this tab opens or something that changes the numbers happened.
  useEffect(() => {
    let live = true;
    invoke<HomeSummary>("home_summary")
      .then((h) => { if (live) { setHome(h); setFailed(false); } })
      .catch(() => { if (live) setFailed(true); });
    return () => { live = false; };
  }, [refreshKey]);

  const rules = home ? rulesLine(home) : null;
  const recent = report ? recentProjects(report.projects, 5) : [];
  const wasted = report ? report.duplicates.groups.filter((g) => !g.noise).reduce((s, g) => s + g.wasted_bytes, 0) : 0;

  return (
    <div className="home">
      <section aria-labelledby="home-attn">
        <h3 id="home-attn">Needs your attention</h3>
        {failed && <p className="warn" role="alert">Could not read the archive summary. Your files are not affected.</p>}
        {!home && !failed && <p className="muted">Loading…</p>}
        {rules && (
          <p>
            {rules.text}{" "}
            {rules.action && <button className="linklike" onClick={() => onGo("rules")}>Open Rules</button>}
          </p>
        )}
        {home?.problems.map((p) => <p className="warn" key={p}>{p}</p>)}
        {report
          ? (wasted > 0
              ? <p>The last scan found duplicate copies you could archive. <button className="linklike" onClick={() => onGo("dupes")}>Review duplicates</button></p>
              : <p className="muted">The last scan found no duplicate copies.</p>)
          : <p className="muted">{hasFolders ? "Press Scan to look for duplicates and projects in the folders you added." : "Add a folder above, then Scan, to see duplicates and your projects here."}</p>}
      </section>

      <section aria-labelledby="home-proj">
        <h3 id="home-proj">Recently changed projects</h3>
        {recent.length === 0 && <p className="muted">{report ? "No projects were found in the scanned folders." : "Projects appear here after a scan."}</p>}
        {recent.length > 0 && (
          <ul className="home-list">
            {recent.map((p) => (
              <li key={p.path}>
                <span className="home-name" title={p.name}>{p.name}</span>
                <span className="mono muted home-path" title={p.path}>{short(p.path)}</span>
                <span className="muted">{agoLabel(p.last_modified, now)}</span>
              </li>
            ))}
          </ul>
        )}
        {report && report.projects.length > 0 && <button className="linklike" onClick={() => onGo("projects")}>All {report.projects.length} projects — open, check changes</button>}
      </section>

      <section aria-labelledby="home-arch">
        <h3 id="home-arch">Archive</h3>
        {home && <p>{archiveLine(home, now)}</p>}
        <p className="muted">Nothing is ever deleted. You empty the archive yourself.</p>
        <div className="row">
          <button className="linklike" onClick={() => onGo("history")}>History and undo</button>
          {home && home.archive.batches > 0 && (
            <button className="linklike" onClick={() => {
              setRevealErr(null);
              invoke("reveal_in_finder", { path: home.archive_dir }).catch(() => setRevealErr("The archive folder could not be found. It may have been moved or renamed."));
            }}>
              Show in {fileManagerName(os)}
            </button>
          )}
          {revealErr && <span className="warn" role="alert">{revealErr}</span>}
        </div>
      </section>
    </div>
  );
}
