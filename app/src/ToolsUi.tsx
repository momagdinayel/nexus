import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { useShort } from "./InfoContext";
import { humanBytes } from "./home";
import { T, t, tb, tp } from "./i18n";
import {
  ageLabel, archiveCheckHeadline, cleanArchiveCheck, cleanOldReport, cleanProtected, importLine, oldHeadline,
  type ArchiveCheck, type OldReport, type ProtectedView,
} from "./tools";

const msg = (e: unknown) => tb(String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, ""));
const clampNum = (s: string, max: number) => Math.min(max, Math.max(0, Math.floor(Number(s) || 0)));

/** Big files that have not been touched for a long time. From the last scan; nothing is read again. */
export function OldFilesTab({ selected, toggle, onArchive }: { selected: Set<string>; toggle: (p: string) => void; onArchive: () => void }) {
  const short = useShort();
  const [mb, setMb] = useState("100");
  const [days, setDays] = useState("365");
  const [rep, setRep] = useState<OldReport | null>(null);
  const [shown, setShown] = useShown(String(rep?.total ?? 0) + "|" + String(rep?.files[0]?.path));
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function run() {
    setBusy(true); setErr(null);
    try { setRep(cleanOldReport(await invoke("old_files_find", { minMb: clampNum(mb, 1_000_000), minDays: clampNum(days, 100_000) }))); }
    catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  useEffect(() => { run(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const moreThanListed = rep !== null && rep.total > rep.files.length;
  return (
    <>
      <p className="muted">{t("Big files nobody has changed for a long time. A date can be wrong (copying resets it), so look before you archive anything.")}</p>
      <div className="row">
        <label className="field inline">{t("At least (MB)")}<input type="number" min={0} value={mb} onChange={(e) => setMb(e.target.value)} /></label>
        <label className="field inline">{t("Untouched for (days)")}<input type="number" min={0} value={days} onChange={(e) => setDays(e.target.value)} /></label>
        <button className="primary" onClick={run} disabled={busy}>{busy ? t("Looking…") : t("Look again")}</button>
      </div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && (
        <>
          <p role="status">{oldHeadline(rep)}</p>
          {rep.unknown_age > 0 && <p className="muted">{tp("{n} big file has no usable date, so it is not listed.|{n} big files have no usable date, so they are not listed.", rep.unknown_age)}</p>}
          {moreThanListed && rep && <p className="muted">{t("The biggest {n} are listed.", { n: rep.files.length })}</p>}
          {visibleSlice(rep.files, shown).map((f) => (
            <label className="row-item" key={f.path}>
              <input type="checkbox" checked={selected.has(f.path)} onChange={() => toggle(f.path)} aria-label={t("Select {path}", { path: f.path })} />
              <span className="mono path" title={f.path}>{short(f.path)}</span>
              <span className="muted">{humanBytes(f.size)} · {ageLabel(f.age_days)}</span>
            </label>
          ))}
          <MoreBar shown={shown} total={rep.files.length} setShown={setShown} />
          {selected.size > 0 && <p><button className="linklike" onClick={onArchive}>{t("Preview archiving the {n} selected", { n: selected.size })}</button></p>}
        </>
      )}
    </>
  );
}

/** "Is everything I archived still there?" Reads every archived file; changes nothing. */
export function ArchiveCheckBox() {
  const short = useShort();
  const [busy, setBusy] = useState(false);
  const [rep, setRep] = useState<ArchiveCheck | null>(null);
  const [err, setErr] = useState<string | null>(null);
  async function run() {
    setBusy(true); setErr(null);
    try { setRep(cleanArchiveCheck(await invoke("archive_check_run"))); }
    catch (e) { setErr(String(e).includes("cancelled") ? t("Cancelled. Nothing was changed.") : msg(e)); } finally { setBusy(false); }
  }
  async function cancel() { try { await invoke("scan_cancel"); } catch { /* ignore */ } }
  const list = (label: string, items: ArchiveCheck["missing"]) => items.slice(0, 50).map((p) => (
    <div key={label + p.path} className="mono path warn" title={p.path}>{label}: {short(p.path)} <span className="muted">· {tb(p.detail)}</span></div>
  ));
  return (
    <section className="check-box" aria-label={t("Check the archive")}>
      <h2>{t("Check the archive")}</h2>
      <p className="muted">{t("Reads every archived file to make sure it is still there and has not changed since the last check. It only reports: nothing is moved, repaired or deleted.")}</p>
      <div className="row">
        <button onClick={run} disabled={busy}>{busy ? t("Checking…") : rep ? t("Check again") : t("Check the archive")}</button>
        {busy && <button className="danger" onClick={cancel}>{t("Cancel")}</button>}
      </div>
      {err && <p className="warn" role="alert">{err}</p>}
      {rep && (
        <div role="status">
          <p>{archiveCheckHeadline(rep)}</p>
          {list(t("Missing"), rep.missing)}{list(t("Changed"), rep.changed)}{list(t("Could not read"), rep.unreadable)}
          {rep.truncated && <p className="muted">{t("More problems exist than are listed.")}</p>}
          {rep.newly_fingerprinted > 0 && <p className="muted">{tp("{n} file was recorded for the first time; later checks compare against it.|{n} files were recorded for the first time; later checks compare against them.", rep.newly_fingerprinted)}</p>}
          {rep.rule_batches_skipped > 0 && <p className="muted">{tp("{n} batch made by your rules was not checked (those files live in folders you chose).|{n} batches made by your rules were not checked (those files live in folders you chose).", rep.rule_batches_skipped)}</p>}
        </div>
      )}
    </section>
  );
}

/** Folders NEXUS must leave alone. */
export function ProtectedBox() {
  const short = useShort();
  const [list, setList] = useState<ProtectedView[]>([]);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => { invoke("protected_get").then((v) => setList(cleanProtected(v))).catch(() => {}); }, []);
  async function add() { setErr(null); try { setList(cleanProtected(await invoke("protected_add_pick"))); } catch (e) { setErr(msg(e)); } }
  async function remove(p: ProtectedView) { setErr(null); try { setList(cleanProtected(await invoke("protected_remove", { path: p.path }))); } catch (e) { setErr(msg(e)); } }
  return (
    <section className="protected-box" aria-label={t("Leave these folders alone")}>
      <h2>{t("Leave these folders alone")}</h2>
      <p className="muted">{t("A protected folder is not listed in scans, and NEXUS will never archive a file from it or move one with a rule. It only makes NEXUS do less.")}</p>
      {list.length === 0 && <p className="muted">{t("No protected folders.")}</p>}
      <ul className="pack-list">
        {list.map((p) => (
          <li key={p.path}>
            <div><span className="mono path" title={p.path}>{short(p.path)}</span>{!p.exists && <span className="tag"> {t("not found")}</span>}</div>
            <button className="linklike" onClick={() => remove(p)} aria-label={t("Stop protecting {path}", { path: p.path })}>{t("Remove")}</button>
          </li>
        ))}
      </ul>
      <button className="linklike" onClick={add}>{t("Protect a folder…")}</button>
      {err && <p className="warn" role="alert">{err}</p>}
    </section>
  );
}

/** Save the rules, pinned and protected folders and the update choice to a file, or load such a file. */
export function SettingsFileBox() {
  const [note, setNote] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [portable, setPortable] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => { invoke("portable_status").then((v) => setPortable(typeof v === "string" && v ? v : null)).catch(() => {}); }, []);
  async function save() {
    setBusy(true); setErr(null); setNote(null);
    try { const r = (await invoke("settings_export")) as { path?: string | null } | null; if (r && typeof r.path === "string") setNote(t("Saved to {path}", { path: r.path })); }
    catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  async function load() {
    setBusy(true); setErr(null); setNote(null);
    try { const r = (await invoke("settings_import")) as { report?: unknown } | null; if (r && r.report) setNote(importLine(r.report)); }
    catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  return (
    <section className="settings-file" aria-label={t("Move your settings")}>
      <h2>{t("Move your settings to another computer")}</h2>
      <p className="muted">{t("Saves your rules, pinned and protected folders and your update choice to one file. It never includes the secret check or the weekly summary: those you switch on again on each computer. Loaded rules arrive switched off.")}</p>
      <div className="row">
        <button onClick={save} disabled={busy}>{t("Save settings to a file…")}</button>
        <button onClick={load} disabled={busy}>{t("Load settings from a file…")}</button>
      </div>
      {note && <p className="ok" role="status">{note}</p>}
      {err && <p className="warn" role="alert">{err}</p>}
      {portable && <p className="muted"><T k="Portable mode: your data is kept in <code>{path}</code>, next to the program." vars={{ path: portable }} /></p>}
    </section>
  );
}
