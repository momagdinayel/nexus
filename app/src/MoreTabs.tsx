import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { useInfo, useShort } from "./InfoContext";
import { fileManagerName } from "./appInfo";
import { agoLabel } from "./hub";
import { humanBytes, plural } from "./home";
import { asList, withLists } from "./v3";
import {
  hygieneText, needsAttention, sortHygiene,
  type BatchInfo, type Comparison, type HygieneReport, type PackInfo, type UpdateInfo,
} from "./v2";

const msg = (e: unknown) => String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, "");

/** Uncommitted and unpushed work across every git project, and repositories in odd places. */
export function HygieneTab() {
  const short = useShort();
  const [rep, setRep] = useState<HygieneReport | null>(null);
  const [shownRepos, setShownRepos] = useShown(String(rep?.items.length ?? 0) + "|" + String(rep?.items[0]?.path));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  async function run() {
    setBusy(true); setErr(null);
    try { setRep(withLists<HygieneReport>(await invoke("hygiene"), ["items", "unusual"])); } catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  const items = rep ? sortHygiene(rep.items) : [];
  const attn = items.filter(needsAttention).length;
  return (
    <>
      <p className="muted">Checks every Git project from your last scan for work that is not committed or not pushed. It runs a read-only <span className="mono">git status</span> in each one and changes nothing.</p>
      <div className="row"><button className="primary" onClick={run} disabled={busy}>{busy ? "Checking…" : rep ? "Check again" : "Check all projects"}</button></div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && (
        <>
          <p role="status">{items.length === 0 ? "No Git projects in the last scan." : attn === 0 ? "Nothing is waiting to be committed or pushed." : `${plural(attn, "project")} with work to commit or push.`}</p>
          {rep.unusual.map((u) => (
            <div className="skipped" key={u.path}><strong>Unusual repository.</strong> {u.why}<div className="mono path">{short(u.path)}</div></div>
          ))}
          {visibleSlice(items, shownRepos).map((h) => (
            <div className="project" key={h.path}>
              <div className="mono">{short(h.path)}</div>
              <div className={h.problem ? "muted" : needsAttention(h) ? "warn" : "muted"}>{hygieneText(h)}</div>
            </div>
          ))}
          <MoreBar shown={shownRepos} total={items.length} setShown={setShownRepos} />
        </>
      )}
    </>
  );
}

/** What the archive holds, batch by batch, biggest first. Emptying it stays a manual step. */
export function ArchiveTab({ onUndo }: { onUndo: (id: string) => void }) {
  const { os } = useInfo();
  const [rows, setRows] = useState<BatchInfo[] | null>(null);
  const [failed, setFailed] = useState(false);
  const now = Math.floor(Date.now() / 1000);
  useEffect(() => { invoke("archive_overview_get").then((v) => setRows(asList<BatchInfo>(v))).catch(() => setFailed(true)); }, []);
  const total = (rows ?? []).reduce((s, r) => s + r.bytes, 0);
  const held = (rows ?? []).filter((r) => r.files > 0);
  return (
    <>
      <p className="muted">NEXUS never deletes. When you are sure you do not need something, empty the archive yourself in {fileManagerName(os)}. Undo puts a whole batch back.</p>
      {failed && <p className="warn" role="alert">Could not read the archive.</p>}
      {rows && held.length === 0 && <p className="muted">The archive is empty.</p>}
      {held.length > 0 && <p role="status">{humanBytes(total)} in {plural(held.length, "batch", "batches")}, biggest first.</p>}
      {held.map((r) => (
        <div className="card" key={r.batch_id}>
          <div className="card-h">
            {humanBytes(r.bytes)} <span className="muted">· {plural(r.files, "file")} · {agoLabel(r.created_at, now)}{r.label ? ` · ${r.label}` : ""}</span>
            <button className="link" onClick={() => onUndo(r.batch_id)}>Undo</button>
          </div>
        </div>
      ))}
    </>
  );
}

/** Pick two files from a "similar names" group and see what differs. Never says which is newer. */
export function CompareBox({ a, b, onClose }: { a: string; b: string; onClose: () => void }) {
  const short = useShort();
  const [c, setC] = useState<Comparison | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    invoke("compare", { a, b }).then((r) => { if (!live) return; const o = r as Comparison | null; if (o && typeof o === "object" && o.a && o.b) setC({ ...o, diff: Array.isArray(o.diff) ? o.diff : null }); else setErr("NEXUS could not read the comparison."); }).catch((e) => live && setErr(msg(e)));
    return () => { live = false; };
  }, [a, b]);
  const fmt = (t: number | null) => (t == null ? "date unknown" : new Date(t * 1000).toLocaleString());
  return (
    <div className="card compare">
      <div className="card-h">Compare <button className="link" onClick={onClose}>Close</button></div>
      <div className="cmp-cols">
        {[["A", a, c?.a], ["B", b, c?.b]].map(([k, p, info]) => (
          <div key={k as string}><strong>{k as string}</strong> <span className="mono path" title={p as string}>{short(p as string)}</span>
            {info && <div className="muted">{humanBytes((info as Comparison["a"]).size)} · modified {fmt((info as Comparison["a"]).mtime)}</div>}</div>
        ))}
      </div>
      <p className="muted">NEXUS shows the differences only. It does not say which file is newer or correct.</p>
      {err && <p className="warn" role="alert">{err}</p>}
      {!c && !err && <p className="muted">Comparing…</p>}
      {c?.identical && <p role="status">The two files are identical.</p>}
      {c && !c.identical && c.reason && <p className="muted">{c.reason}</p>}
      {c?.diff && (
        <pre className="diff" aria-label="Differences, A to B">
          {c.diff.map((l, i) => (
            <div key={i} className={`dl ${l.kind}`}>{l.kind === "removed" ? "− " : l.kind === "added" ? "+ " : "  "}{l.text}</div>
          ))}
          {c.truncated && <div className="muted">…more differences not shown</div>}
        </pre>
      )}
    </div>
  );
}

/** Ready-made rule packs, all added switched OFF. */
export function PacksBox({ onAdded }: { onAdded: () => void }) {
  const [packs, setPacks] = useState<PackInfo[]>([]);
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => { invoke("packs_list").then((v) => setPacks(asList<PackInfo>(v))).catch(() => {}); }, []);
  async function add(id: string | null) {
    setNote(null);
    try {
      await invoke(id ? "packs_add" : "downloads_tidyup_add", id ? { id } : {});
      setNote("Added, switched off. Review them below, then switch on what you want. Nothing moves until you preview and confirm.");
      onAdded();
    } catch (e) { setNote(msg(e)); }
  }
  return (
    <section className="packs" aria-label="Rule packs">
      <h3>Ready-made rules</h3>
      <p className="muted">Each pack adds rules that are <strong>switched off</strong>. You review the preview before anything moves.</p>
      <button onClick={() => add(null)}>Set up Downloads tidy-up</button>
      <ul className="pack-list">
        {packs.map((p) => (
          <li key={p.id}><div><strong>{p.title}</strong> <span className="muted">{plural(p.rules, "rule")}</span><div className="muted">{p.about}</div></div>
            <button onClick={() => add(p.id)}>Add</button></li>
        ))}
      </ul>
      {note && <p role="status">{note}</p>}
    </section>
  );
}

/** "Check for updates": the only thing in NEXUS that uses the network, and only when pressed. */
export function UpdateBox() {
  const [u, setU] = useState<UpdateInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  async function check() {
    setBusy(true); setErr(null);
    try { const u = (await invoke("update_check")) as UpdateInfo | null; setU(u && typeof u === "object" && typeof u.message === "string" ? u : { current: "", latest: null, newer: false, page: "", message: "NEXUS could not read the answer." }); } catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  return (
    <div className="update">
      <button className="linklike" onClick={check} disabled={busy}>{busy ? "Checking…" : "Check for updates"}</button>
      {u && <span role="status"> {u.message} {u.newer && <button className="linklike" onClick={() => invoke("update_open_page").catch((e) => setErr(msg(e)))}>Open the download page</button>}</span>}
      {err && <span className="warn" role="alert"> {err}</span>}
    </div>
  );
}
