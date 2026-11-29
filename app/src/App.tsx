import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ScanReport } from "./types";

type Tab = "dupes" | "similar" | "projects" | "secrets";

const human = (n: number) => {
  const u = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i ? 1 : 0)} ${u[i]}`;
};
const short = (p: string) => p.replace(/^\/Users\/[^/]+/, "~");

export function App() {
  const [folders, setFolders] = useState<string[]>([]);
  const [report, setReport] = useState<ScanReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("dupes");
  const [query, setQuery] = useState("");

  async function addFolder() {
    const list = await invoke<string[]>("pick_folders");
    if (list.length === 0) return;
    setFolders((f) => Array.from(new Set([...f, ...list])));
  }

  async function runScan() {
    setBusy(true); setError(null);
    try {
      setReport(await invoke<ScanReport>("scan", { paths: folders }));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const q = query.trim().toLowerCase();
  const match = (paths: string[]) => !q || paths.some((p) => p.toLowerCase().includes(q));

  const reclaimable = useMemo(
    () => report?.duplicates.groups.reduce((s, g) => s + g.wasted_bytes, 0) ?? 0,
    [report],
  );

  return (
    <div className="app">
      <header>
        <h1>NEXUS</h1>
        <span className="badge">read-only</span>
      </header>

      <section className="panel">
        <div className="row">
          <button onClick={addFolder} disabled={busy}>Add folder…</button>
          <button className="primary" onClick={runScan} disabled={busy || folders.length === 0}>
            {busy ? "Scanning…" : "Scan"}
          </button>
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
        {error && <p className="error" role="alert">{error}</p>}
      </section>

      {report && (
        <>
          <section className="stats">
            <Stat label="Files scanned" value={report.files_scanned.toLocaleString()} />
            <Stat label="Duplicate groups" value={String(report.duplicates.groups.length)} />
            <Stat label="Reclaimable" value={human(reclaimable)} />
            <Stat label="Scan time" value={`${report.walk_ms + report.hash_ms} ms`} />
          </section>

          <nav className="tabs">
            <TabBtn id="dupes" tab={tab} set={setTab} n={report.duplicates.groups.length}>True duplicates</TabBtn>
            <TabBtn id="similar" tab={tab} set={setTab} n={report.similar.length}>Similar names</TabBtn>
            <TabBtn id="projects" tab={tab} set={setTab} n={report.projects.length}>Projects</TabBtn>
            <TabBtn id="secrets" tab={tab} set={setTab} n={report.secret_name_warnings.length}>Sensitive names</TabBtn>
            <input className="search" placeholder="Filter by path…" value={query} onChange={(e) => setQuery(e.target.value)} />
          </nav>

          <main>
            {tab === "dupes" && (
              <>
                <p className="muted">Identical content (full BLAKE3 match), regardless of filename.</p>
                {report.duplicates.groups.filter((g) => match(g.paths)).map((g) => (
                  <div className="card" key={g.hash}>
                    <div className="card-h">{human(g.size)} × {g.paths.length} copies <span className="muted">· {human(g.wasted_bytes)} reclaimable</span></div>
                    {g.paths.map((p) => <Path key={p} p={p} />)}
                  </div>
                ))}
              </>
            )}
            {tab === "similar" && (
              <>
                <p className="muted">Candidates only. NEXUS does not decide which file is newest or correct.</p>
                {report.similar.filter((g) => match(g.paths)).map((g, i) => (
                  <div className="card" key={i}>
                    <div className="card-h">{g.base} <span className="tag">{g.kind === "VersionedName" ? "versions / copies" : "archive beside folder"}</span></div>
                    {g.paths.map((p) => <Path key={p} p={p} />)}
                  </div>
                ))}
              </>
            )}
            {tab === "projects" && (
              <table>
                <thead><tr><th>Project</th><th>Stack</th><th>Git</th><th>Location</th></tr></thead>
                <tbody>
                  {report.projects.filter((p) => match([p.path, p.name])).map((p) => (
                    <tr key={p.path}><td>{p.name}</td><td>{p.stack.join(", ") || "—"}</td>
                      <td>{p.has_git ? "yes" : <span className="warn">no</span>}</td>
                      <td className="mono">{short(p.path)}</td></tr>
                  ))}
                </tbody>
              </table>
            )}
            {tab === "secrets" && (
              <>
                <p className="muted">Filename hints only. File contents are never read, so this is a hint, not a guarantee.</p>
                {report.secret_name_warnings.filter((s) => match([s.path])).map((s) => (
                  <div className="row-item" key={s.path}><Path p={s.path} /><span className="tag">{s.reason}</span></div>
                ))}
              </>
            )}
          </main>
        </>
      )}
    </div>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return <div className="stat"><div className="stat-v">{value}</div><div className="stat-l">{label}</div></div>;
}
function TabBtn(props: { id: Tab; tab: Tab; set: (t: Tab) => void; n: number; children: React.ReactNode }) {
  return (
    <button className={props.tab === props.id ? "tab active" : "tab"} onClick={() => props.set(props.id)}>
      {props.children} <span className="count">{props.n}</span>
    </button>
  );
}
function Path({ p }: { p: string }) {
  return <div className="mono path" title={p}>{short(p)}</div>;
}
