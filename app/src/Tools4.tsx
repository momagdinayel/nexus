import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { useShort } from "./InfoContext";
import { humanBytes } from "./home";
import { agoLabel } from "./hub";
import {
  asArchivedHits, asRebuildable, asVerify, clampDays, clampMb, findHeadline, idleLabel, kindLabel, rebuildableHeadline, verifyHeadline, verifySections,
  type ArchivedHit, type RebuildableReport, type VerifyReport,
} from "./v4";

const msg = (e: unknown) => String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, "");
const cancelled = (e: unknown) => String(e).includes("cancelled");
async function cancel() { try { await invoke("scan_cancel"); } catch { /* ignore */ } }

/** One line of a folder choice: the Choose button, and the folder once chosen. */
function FolderPick({ label, purpose, value, onPick, disabled }: { label: string; purpose: "original" | "copy"; value: string | null; onPick: (p: string) => void; disabled: boolean }) {
  const short = useShort();
  async function choose() {
    try {
      const p = await invoke("pick_folder", { purpose });
      if (typeof p === "string" && p) onPick(p);
    } catch { /* the dialog was closed or could not open: nothing chosen */ }
  }
  return (
    <div className="row">
      <button onClick={choose} disabled={disabled}>{value ? `Change ${label.toLowerCase()}…` : `Choose ${label.toLowerCase()}…`}</button>
      <span className={value ? "mono path" : "muted"} title={value ?? undefined}>{value ? short(value) : `No ${label.toLowerCase()} chosen yet`}</span>
    </div>
  );
}

/** Compare a folder with its copy. Read-only; the answer says what was compared, never "backed up". */
export function VerifyTab() {
  const short = useShort();
  const [original, setOriginal] = useState<string | null>(null);
  const [copy, setCopy] = useState<string | null>(null);
  const [rep, setRep] = useState<VerifyReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [shown, setShown] = useShown(String(rep?.missing.length ?? 0) + "|" + String(rep?.different.length ?? 0) + "|" + String(rep?.extra.length ?? 0));

  // Choosing a different folder makes the old answer stale: it is cleared rather than left on screen.
  const pickO = (p: string) => { setOriginal(p); setRep(null); setErr(null); };
  const pickC = (p: string) => { setCopy(p); setRep(null); setErr(null); };

  async function run() {
    if (!original || !copy) return;
    setBusy(true); setErr(null); setRep(null);
    try {
      const r = asVerify(await invoke("verify_folders", { original, copy }));
      if (r) setRep(r); else setErr("NEXUS could not read the answer. Nothing was changed.");
    } catch (e) {
      setErr(cancelled(e) ? "Cancelled. Nothing was changed." : msg(e));
    } finally { setBusy(false); }
  }
  const sections = rep ? verifySections(rep) : [];
  return (
    <>
      <p className="muted">Is a copy complete? Choose the original folder and its copy (on a USB drive, a server or a backup). NEXUS reads every file in both and compares the <strong>content</strong>, not just names and sizes. It only reads: nothing in either folder is changed.</p>
      <FolderPick label="Original" purpose="original" value={original} onPick={pickO} disabled={busy} />
      <FolderPick label="Copy" purpose="copy" value={copy} onPick={pickC} disabled={busy} />
      <div className="row">
        <button className="primary" onClick={run} disabled={busy || !original || !copy}>{busy ? "Comparing…" : rep ? "Compare again" : "Compare"}</button>
        {busy && <button className="danger" onClick={cancel}>Cancel</button>}
      </div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && (
        <>
          <p role="status" className={rep.identical ? "" : "warn"}><strong>{verifyHeadline(rep)}</strong></p>
          <p className="muted">{rep.files_in_original.toLocaleString()} files in the original, {rep.files_in_copy.toLocaleString()} in the copy. Operating-system litter such as .DS_Store and Thumbs.db is ignored. Files inside node_modules and hidden folders are compared too.</p>
          {sections.map((sec) => {
            const rows = visibleSlice(sec.items, shown);
            return (
              <div className="card" key={sec.id}>
                <div className="card-h">{sec.title} <span className="muted">· {sec.items.length.toLocaleString()}{rep.truncated ? "+" : ""}</span></div>
                {rows.map((d) => (
                  <div className="row-item" key={d.path}><span className="mono path" title={d.path}>{d.path}</span><span className="muted">{d.detail}</span></div>
                ))}
                <MoreBar shown={shown} total={sec.items.length} setShown={setShown} />
              </div>
            );
          })}
          {rep.unreadable_folders.length > 0 && (
            <div className="skipped"><strong>Could not read {rep.unreadable_folders.length} folder{rep.unreadable_folders.length === 1 ? "" : "s"}</strong>, so the answer may be incomplete:
              {rep.unreadable_folders.slice(0, 10).map((f) => <div className="mono path" key={f}>{short(f)}</div>)}
            </div>
          )}
          {rep.truncated && <p className="muted">More differences exist than are listed. Fix what is shown, then compare again.</p>}
        </>
      )}
    </>
  );
}

/** "Where did my file go?": a search across every batch NEXUS has archived, with restore. */
export function FindArchivedTab({ onRestored }: { onRestored: () => void }) {
  const short = useShort();
  const [q, setQ] = useState("");
  const [asked, setAsked] = useState("");
  const [hits, setHits] = useState<ArchivedHit[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [shown, setShown] = useShown(asked + "|" + String(hits?.length ?? 0));
  const now = Math.floor(Date.now() / 1000);

  async function search() {
    const query = q.trim();
    if (!query) { setHits(null); setAsked(""); return; }
    setBusy(true); setErr(null); setNote(null);
    try { setHits(asArchivedHits(await invoke("archive_find", { query, limit: 200 }))); setAsked(query); }
    catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  async function restore(h: ArchivedHit) {
    setNote(null); setErr(null);
    try {
      const r = await invoke<{ restored?: number; failed?: { reason?: string }[] }>("archive_undo_file", { batchId: h.batch_id, original: h.original });
      if (r && r.restored === 1) { setNote(`Restored ${h.original.split(/[\\/]/).pop()} to its original place.`); onRestored(); await search(); }
      else setNote(`Not restored: ${r?.failed?.[0]?.reason ?? "unknown reason"}. The file stays safe where it is.`);
    } catch (e) { setErr(msg(e)); }
  }
  const rows = visibleSlice(hits ?? [], shown);
  return (
    <>
      <p className="muted">Looking for something you archived? Type part of its name or folder. This searches NEXUS's own records of what it moved; it never opens your files.</p>
      <form className="row" onSubmit={(e) => { e.preventDefault(); void search(); }}>
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Part of a file name or folder…" aria-label="Search archived files" maxLength={200} />
        <button className="primary" type="submit" disabled={busy || !q.trim()}>{busy ? "Searching…" : "Find"}</button>
      </form>
      {err && <p className="error" role="alert">{err}</p>}
      {note && <p role="status">{note}</p>}
      {hits && <p role="status">{findHeadline(asked, hits)}</p>}
      {rows.map((h) => (
        <div className="card" key={h.batch_id + "|" + h.original}>
          <div className="card-h">
            {h.original.split(/[\\/]/).pop()} <span className="muted">· {humanBytes(h.size)} · archived {agoLabel(h.archived_at, now)}{h.label ? ` · ${h.label}` : ""}</span>
            {!h.missing && <button className="link" onClick={() => restore(h)}>Restore</button>}
          </div>
          <div className="mono path" title={h.original}>was: {short(h.original)}</div>
          {h.missing
            ? <div className="warn">The archived copy is not there any more: it was removed outside NEXUS, so it cannot be restored.</div>
            : <div className="mono path muted" title={h.archived}>now: {short(h.archived)}</div>}
        </div>
      ))}
      {hits && <MoreBar shown={shown} total={hits.length} setShown={setShown} />}
    </>
  );
}

/** Folders that can be made again, in projects nobody has touched for a long time. Lists only. */
export function RebuildableTab() {
  const short = useShort();
  const [days, setDays] = useState("90");
  const [mb, setMb] = useState("50");
  const [rep, setRep] = useState<RebuildableReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [shown, setShown] = useShown(String(rep?.items.length ?? 0) + "|" + String(rep?.items[0]?.path));
  const [copied, setCopied] = useState<string | null>(null);

  async function run() {
    setBusy(true); setErr(null);
    try {
      const r = asRebuildable(await invoke("rebuildable_find", { days: clampDays(days), minMb: clampMb(mb) }));
      if (r) setRep(r); else setErr("NEXUS could not read the answer. Nothing was changed.");
    } catch (e) { setErr(cancelled(e) ? "Cancelled. Nothing was changed." : msg(e)); } finally { setBusy(false); }
  }
  async function copy(cmd: string, id: string) {
    try { await navigator.clipboard.writeText(cmd); setCopied(id); setTimeout(() => setCopied((c) => (c === id ? null : c)), 2000); } catch { /* clipboard not available: the command is on screen to select */ }
  }
  const rows = visibleSlice(rep?.items ?? [], shown);
  return (
    <>
      <p className="muted">Dependency and build folders you can make again, in projects you have not touched for a while. A folder is listed only when a project file next to it proves what it is. <strong>NEXUS never deletes anything</strong>: this is a list and the command that rebuilds each one.</p>
      <div className="row">
        <label className="check">Idle for at least <input className="num" inputMode="numeric" value={days} onChange={(e) => setDays(e.target.value.replace(/[^0-9]/g, "").slice(0, 5))} aria-label="Days idle" disabled={busy} /> days</label>
        <label className="check">and at least <input className="num" inputMode="numeric" value={mb} onChange={(e) => setMb(e.target.value.replace(/[^0-9]/g, "").slice(0, 7))} aria-label="Megabytes" disabled={busy} /> MB</label>
      </div>
      <div className="row">
        <button className="primary" onClick={run} disabled={busy}>{busy ? "Looking…" : rep ? "Look again" : "Find rebuildable folders"}</button>
        {busy && <button className="danger" onClick={cancel}>Cancel</button>}
      </div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && <p role="status"><strong>{rebuildableHeadline(rep, humanBytes)}</strong></p>}
      {rep && rep.age_unknown > 0 && <p className="muted">{rep.age_unknown} folder{rep.age_unknown === 1 ? "" : "s"} left out because the project's age could not be established.</p>}
      {rep && rep.unreadable_folders.length > 0 && <p className="warn">{rep.unreadable_folders.length} folder{rep.unreadable_folders.length === 1 ? "" : "s"} could not be read, so the list may be incomplete.</p>}
      {rows.map((i) => (
        <div className="card" key={i.path}>
          <div className="card-h">{humanBytes(i.bytes)}{i.size_is_lower_bound ? "+" : ""} <span className="muted">· {kindLabel(i.kind)} · {idleLabel(i.days_idle)}</span></div>
          <div className="mono path" title={i.path}>{short(i.path)}</div>
          {i.size_is_lower_bound && <div className="muted">At least this size: part of it could not be read.</div>}
          <div className="row">
            <span className="muted">To make it again:</span> <code className="mono">{i.regenerate}</code>
            <button className="link" onClick={() => copy(i.regenerate, i.path)}>{copied === i.path ? "Copied" : "Copy command"}</button>
          </div>
        </div>
      ))}
      {rep && <MoreBar shown={shown} total={rep.items.length} setShown={setShown} />}
    </>
  );
}
