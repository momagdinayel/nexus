import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { useInfo, useShort } from "./InfoContext";
import { fileManagerName } from "./appInfo";
import { agoLabel } from "./hub";
import { humanBytes } from "./home";
import { T, dateLocale, t, tb, tp } from "./i18n";
import { asList, withLists } from "./checks";
import {
  hygieneText, needsAttention, sortHygiene,
  type BatchInfo, type Comparison, type HygieneReport, type PackInfo, type UpdateInfo,
} from "./everyday";

/** The update sentence, built here from the fields so it can be translated (the program's own wording is English). */
export function updateText(u: UpdateInfo): string {
  if (u.newer && u.latest) return t("A newer version is available: {latest}. You have {current}.", { latest: u.latest, current: u.current });
  if (u.latest) return t("You have the latest version ({current}).", { current: u.current });
  return t("Could not read the latest version. Try again later, or open the releases page.");
}

const msg = (e: unknown) => tb(String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, ""));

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
      <p className="muted"><T k="Checks every Git project from your last scan for work that is not committed or not pushed. It runs a read-only <code>git status</code> in each one and changes nothing." /></p>
      <div className="row"><button className="primary" onClick={run} disabled={busy}>{busy ? t("Checking…") : rep ? t("Check again") : t("Check all projects")}</button></div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && (
        <>
          <p role="status">{items.length === 0 ? t("No Git projects in the last scan.") : attn === 0 ? t("Nothing is waiting to be committed or pushed.") : tp("{n} project with work to commit or push.|{n} projects with work to commit or push.", attn)}</p>
          {rep.unusual.map((u) => (
            <div className="skipped" key={u.path}><strong>{t("Unusual repository.")}</strong> {tb(u.why)}<div className="mono path">{short(u.path)}</div></div>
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
      <p className="muted">{t("NEXUS never deletes. When you are sure you do not need something, empty the archive yourself in {app}. Undo puts a whole batch back.", { app: fileManagerName(os) })}</p>
      {failed && <p className="warn" role="alert">{t("Could not read the archive.")}</p>}
      {rows && held.length === 0 && <p className="muted">{t("The archive is empty.")}</p>}
      {held.length > 0 && <p role="status">{t("{size} in {batches}, biggest first.", { size: humanBytes(total), batches: tp("{n} batch|{n} batches", held.length) })}</p>}
      {held.map((r) => (
        <div className="card" key={r.batch_id}>
          <div className="card-h">
            {humanBytes(r.bytes)} <span className="muted">· {tp("{n} file|{n} files", r.files)} · {agoLabel(r.created_at, now)}{r.label ? ` · ${r.label}` : ""}</span>
            <button className="link" onClick={() => onUndo(r.batch_id)}>{t("Undo")}</button>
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
    invoke("compare", { a, b }).then((r) => { if (!live) return; const o = r as Comparison | null; if (o && typeof o === "object" && o.a && o.b) setC({ ...o, diff: Array.isArray(o.diff) ? o.diff : null }); else setErr(t("NEXUS could not read the comparison.")); }).catch((e) => live && setErr(msg(e)));
    return () => { live = false; };
  }, [a, b]);
  const fmt = (when: number | null) => (when == null ? t("date unknown") : new Date(when * 1000).toLocaleString(dateLocale()));
  return (
    <div className="card compare">
      <div className="card-h">{t("Compare")} <button className="link" onClick={onClose}>{t("Close")}</button></div>
      <div className="cmp-cols">
        {[["A", a, c?.a], ["B", b, c?.b]].map(([k, p, info]) => (
          <div key={k as string}><strong>{k as string}</strong> <span className="mono path" title={p as string}>{short(p as string)}</span>
            {info && <div className="muted">{humanBytes((info as Comparison["a"]).size)} · {t("modified {when}", { when: fmt((info as Comparison["a"]).mtime) })}</div>}</div>
        ))}
      </div>
      <p className="muted">{t("NEXUS shows the differences only. It does not say which file is newer or correct.")}</p>
      {err && <p className="warn" role="alert">{err}</p>}
      {!c && !err && <p className="muted">{t("Comparing…")}</p>}
      {c?.identical && <p role="status">{t("The two files are identical.")}</p>}
      {c && !c.identical && c.reason && <p className="muted">{tb(c.reason)}</p>}
      {c?.diff && (
        <pre className="diff" aria-label={t("Differences, A to B")}>
          {c.diff.map((l, i) => (
            <div key={i} className={`dl ${l.kind}`}>{l.kind === "removed" ? "− " : l.kind === "added" ? "+ " : "  "}{l.text}</div>
          ))}
          {c.truncated && <div className="muted">{t("…more differences not shown")}</div>}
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
      setNote(t("Added, switched off. Review them below, then switch on what you want. Nothing moves until you preview and confirm."));
      onAdded();
    } catch (e) { setNote(msg(e)); }
  }
  return (
    <section className="packs" aria-label={t("Rule packs")}>
      <h2>{t("Ready-made rules")}</h2>
      <p className="muted"><T k="Each pack adds rules that are <b>switched off</b>. You review the preview before anything moves." /></p>
      <button onClick={() => add(null)}>{t("Set up Downloads tidy-up")}</button>
      <ul className="pack-list">
        {packs.map((p) => (
          <li key={p.id}><div><strong>{tb(p.title)}</strong> <span className="muted">{tp("{n} rule|{n} rules", p.rules)}</span><div className="muted">{tb(p.about)}</div></div>
            <button onClick={() => add(p.id)}>{t("Add")}</button></li>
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
  const [installing, setInstalling] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  async function check() {
    setBusy(true); setErr(null);
    try { const u = (await invoke("update_check")) as UpdateInfo | null; setU(u && typeof u === "object" && typeof u.message === "string" ? u : { current: "", latest: null, newer: false, page: "", message: "" }); } catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  async function install() {
    setInstalling(true); setErr(null);
    // On success the app closes and restarts itself, so nothing after this line normally runs.
    try { await invoke("update_install"); } catch (e) { setErr(msg(e)); setInstalling(false); }
  }
  return (
    <div className="update">
      <button className="linklike" onClick={check} disabled={busy || installing}>{busy ? t("Checking…") : t("Check for updates")}</button>
      {u && <span role="status"> {updateText(u)} {u.newer && <>
        <button className="linklike" onClick={install} disabled={installing}>{installing ? t("Installing… NEXUS will restart.") : t("Install update")}</button>{" "}
        <button className="linklike" onClick={() => invoke("update_open_page").catch((e) => setErr(msg(e)))} disabled={installing}>{t("Open the download page")}</button></>}</span>}
      {err && <span className="warn" role="alert"> {err}</span>}
    </div>
  );
}
