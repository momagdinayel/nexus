import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { useShort } from "./InfoContext";
import { humanBytes } from "./home";
import { agoLabel } from "./hub";
import { T, num, t, tb, tp } from "./i18n";
import {
  asArchivedHits, asRebuildable, asVerify, clampDays, clampMb, findHeadline, idleLabel, kindLabel, rebuildableHeadline, verifyHeadline, verifySections,
  type ArchivedHit, type RebuildableReport, type VerifyReport,
} from "./fileTools";

const msg = (e: unknown) => tb(String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, ""));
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
      <button onClick={choose} disabled={disabled}>{value ? t("Change {what}…", { what: label }) : t("Choose {what}…", { what: label })}</button>
      <span className={value ? "mono path" : "muted"} title={value ?? undefined}>{value ? short(value) : t("No {what} chosen yet", { what: label })}</span>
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
      if (r) setRep(r); else setErr(t("NEXUS could not read the answer. Nothing was changed."));
    } catch (e) {
      setErr(cancelled(e) ? t("Cancelled. Nothing was changed.") : msg(e));
    } finally { setBusy(false); }
  }
  const sections = rep ? verifySections(rep) : [];
  return (
    <>
      <p className="muted"><T k="Is a copy complete? Choose the original folder and its copy (on a USB drive, a server or a backup). NEXUS reads every file in both and compares the <b>content</b>, not just names and sizes. It only reads: nothing in either folder is changed." /></p>
      <FolderPick label={t("original")} purpose="original" value={original} onPick={pickO} disabled={busy} />
      <FolderPick label={t("copy")} purpose="copy" value={copy} onPick={pickC} disabled={busy} />
      <div className="row">
        <button className="primary" onClick={run} disabled={busy || !original || !copy}>{busy ? t("Comparing…") : rep ? t("Compare again") : t("Compare")}</button>
        {busy && <button className="danger" onClick={cancel}>{t("Cancel")}</button>}
      </div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && (
        <>
          <p role="status" className={rep.identical ? "" : "warn"}><strong>{verifyHeadline(rep)}</strong></p>
          <p className="muted">{t("{a} in the original, {b} in the copy.", { a: tp("{n} file|{n} files", rep.files_in_original), b: num(rep.files_in_copy) })} {t("Operating-system litter such as .DS_Store and Thumbs.db is ignored. Files inside node_modules and hidden folders are compared too.")}</p>
          {sections.map((sec) => {
            const rows = visibleSlice(sec.items, shown);
            return (
              <div className="card" key={sec.id}>
                <div className="card-h">{t(sec.title)} <span className="muted">· {num(sec.items.length)}{rep.truncated ? "+" : ""}</span></div>
                {rows.map((d) => (
                  <div className="row-item" key={d.path}><span className="mono path" title={d.path}>{d.path}</span><span className="muted">{tb(d.detail)}</span></div>
                ))}
                <MoreBar shown={shown} total={sec.items.length} setShown={setShown} />
              </div>
            );
          })}
          {rep.unreadable_folders.length > 0 && (
            <div className="skipped"><strong>{tp("Could not read {n} folder|Could not read {n} folders", rep.unreadable_folders.length)}</strong>, {t("so the answer may be incomplete:")}
              {rep.unreadable_folders.slice(0, 10).map((f) => <div className="mono path" key={f}>{short(f)}</div>)}
            </div>
          )}
          {rep.truncated && <p className="muted">{t("More differences exist than are listed. Fix what is shown, then compare again.")}</p>}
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
      if (r && r.restored === 1) { setNote(t("Restored {name} to its original place.", { name: h.original.split(/[\\/]/).pop() ?? "" })); onRestored(); await search(); }
      else setNote(t("Not restored: {why}. The file stays safe where it is.", { why: r?.failed?.[0]?.reason ?? t("unknown reason") }));
    } catch (e) { setErr(msg(e)); }
  }
  const rows = visibleSlice(hits ?? [], shown);
  return (
    <>
      <p className="muted">{t("Looking for something you archived? Type part of its name or folder. This searches NEXUS's own records of what it moved; it never opens your files.")}</p>
      <form className="row" onSubmit={(e) => { e.preventDefault(); void search(); }}>
        <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Part of a file name or folder…")} aria-label={t("Search archived files")} maxLength={200} />
        <button className="primary" type="submit" disabled={busy || !q.trim()}>{busy ? t("Searching…") : t("Find")}</button>
      </form>
      {err && <p className="error" role="alert">{err}</p>}
      {note && <p role="status">{note}</p>}
      {hits && <p role="status">{findHeadline(asked, hits)}</p>}
      {rows.map((h) => (
        <div className="card" key={h.batch_id + "|" + h.original}>
          <div className="card-h">
            {h.original.split(/[\\/]/).pop()} <span className="muted">· {humanBytes(h.size)} · {t("archived {when}", { when: agoLabel(h.archived_at, now) })}{h.label ? ` · ${tb(h.label)}` : ""}</span>
            {!h.missing && <button className="link" onClick={() => restore(h)}>{t("Restore")}</button>}
          </div>
          <div className="mono path" title={h.original}>{t("was: {path}", { path: short(h.original) })}</div>
          {h.missing
            ? <div className="warn">{t("The archived copy is not there any more: it was removed outside NEXUS, so it cannot be restored.")}</div>
            : <div className="mono path muted" title={h.archived}>{t("now: {path}", { path: short(h.archived) })}</div>}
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
      if (r) setRep(r); else setErr(t("NEXUS could not read the answer. Nothing was changed."));
    } catch (e) { setErr(cancelled(e) ? t("Cancelled. Nothing was changed.") : msg(e)); } finally { setBusy(false); }
  }
  async function copy(cmd: string, id: string) {
    try { await navigator.clipboard.writeText(cmd); setCopied(id); setTimeout(() => setCopied((c) => (c === id ? null : c)), 2000); } catch { /* clipboard not available: the command is on screen to select */ }
  }
  const rows = visibleSlice(rep?.items ?? [], shown);
  return (
    <>
      <p className="muted"><T k="Dependency and build folders you can make again, in projects you have not touched for a while. A folder is listed only when a project file next to it proves what it is. <b>NEXUS never deletes anything</b>: this is a list and the command that rebuilds each one." /></p>
      <div className="row">
        <label className="check">{t("Idle for at least")} <input className="num" inputMode="numeric" value={days} onChange={(e) => setDays(e.target.value.replace(/[^0-9]/g, "").slice(0, 5))} aria-label={t("Days idle")} disabled={busy} /> {t("days")}</label>
        <label className="check">{t("and at least")} <input className="num" inputMode="numeric" value={mb} onChange={(e) => setMb(e.target.value.replace(/[^0-9]/g, "").slice(0, 7))} aria-label={t("Megabytes")} disabled={busy} /> MB</label>
      </div>
      <div className="row">
        <button className="primary" onClick={run} disabled={busy}>{busy ? t("Looking…") : rep ? t("Look again") : t("Find rebuildable folders")}</button>
        {busy && <button className="danger" onClick={cancel}>{t("Cancel")}</button>}
      </div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && <p role="status"><strong>{rebuildableHeadline(rep, humanBytes)}</strong></p>}
      {rep && rep.age_unknown > 0 && <p className="muted">{tp("{n} folder left out because the project's age could not be established.|{n} folders left out because the project's age could not be established.", rep.age_unknown)}</p>}
      {rep && rep.unreadable_folders.length > 0 && <p className="warn">{tp("{n} folder could not be read, so the list may be incomplete.|{n} folders could not be read, so the list may be incomplete.", rep.unreadable_folders.length)}</p>}
      {rows.map((i) => (
        <div className="card" key={i.path}>
          <div className="card-h">{humanBytes(i.bytes)}{i.size_is_lower_bound ? "+" : ""} <span className="muted">· {kindLabel(i.kind)} · {idleLabel(i.days_idle)}</span></div>
          <div className="mono path" title={i.path}>{short(i.path)}</div>
          {i.size_is_lower_bound && <div className="muted">{t("At least this size: part of it could not be read.")}</div>}
          <div className="row">
            <span className="muted">{t("To make it again:")}</span> <code className="mono">{i.regenerate}</code>
            <button className="link" onClick={() => copy(i.regenerate, i.path)}>{copied === i.path ? t("Copied") : t("Copy command")}</button>
          </div>
        </div>
      ))}
      {rep && <MoreBar shown={shown} total={rep.items.length} setShown={setShown} />}
    </>
  );
}
