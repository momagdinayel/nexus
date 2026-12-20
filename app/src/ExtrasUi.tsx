import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { T, dateLocale, num, t, tb } from "./i18n";
import { humanBytes } from "./home";
import { cleanHistory, historyArchivedLine, historyLine, SHORTCUTS, whatsNewItems, type HistoryRow } from "./extras";

const msg = (e: unknown) => tb(String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, ""));

/** A window with a title that closes on Esc, keeps Tab inside, and gives the focus back where it came from. */
export function Dialog({ title, onClose, children, wide }: { title: string; onClose: () => void; children: React.ReactNode; wide?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    const box = ref.current;
    const focusables = () => Array.from(box?.querySelectorAll<HTMLElement>("button:not(:disabled), [href], input, [tabindex]:not([tabindex='-1'])") ?? []);
    (focusables().find((el) => el.classList.contains("primary")) ?? box)?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close.current(); return; }
      if (e.key !== "Tab") return;
      const f = focusables();
      if (f.length === 0) { e.preventDefault(); return; }
      const first = f[0], last = f[f.length - 1];
      if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
    };
    document.addEventListener("keydown", onKey, true);
    return () => { document.removeEventListener("keydown", onKey, true); opener?.focus?.(); };
  }, []);
  return (
    <div className="modal-bg" role="dialog" aria-modal="true" aria-label={title}>
      <div className="modal" ref={ref} tabIndex={-1} style={wide ? undefined : { width: "min(560px, 100%)" }}>{children}</div>
    </div>
  );
}

const isMac = (os: string) => os === "macos";
export const keyName = (k: string, os: string) => (k === "Mod" ? (isMac(os) ? "⌘" : "Ctrl") : k === "Esc" ? t("Esc") : k === "Tab" ? t("Tab") : k === "Enter" ? t("Enter") : k);

export function ShortcutsDialog({ os, onClose }: { os: string; onClose: () => void }) {
  return (
    <Dialog title={t("Keyboard shortcuts")} onClose={onClose}>
      <h2>{t("Keyboard shortcuts")}</h2>
      <dl className="shortcuts">
        {SHORTCUTS.map((s) => (
          <div key={s.keys.join("+")}>
            <dt>{s.keys.map((k, i) => <span key={k}>{i > 0 && " + "}<kbd>{keyName(k, os)}</kbd></span>)}</dt>
            <dd>{t(s.what)}</dd>
          </div>
        ))}
      </dl>
      <div className="row end"><button className="primary" onClick={onClose}>{t("Close")}</button></div>
    </Dialog>
  );
}

/** Shown once after an update (and on a first run): what is new in this version. */
export function WhatsNewDialog({ version, onClose }: { version: string; onClose: () => void }) {
  return (
    <Dialog title={t("What's new")} onClose={onClose}>
      <h2>{t("What's new in {version}", { version })}</h2>
      <ul className="whatsnew">{whatsNewItems().map((s) => <li key={s}>{s}</li>)}</ul>
      <p className="muted">{t("NEXUS never deletes your files. Everything it moves can be undone from History.")}</p>
      <div className="row end"><button className="primary" onClick={onClose}>{t("Got it")}</button></div>
    </Dialog>
  );
}

/** Compare this scan with the earlier ones of the same folders, and with what was archived in between. */
export function ScanHistoryBox({ refreshKey }: { refreshKey: unknown }) {
  const [rows, setRows] = useState<HistoryRow[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    invoke("scan_history").then((r) => { if (live) { setRows(cleanHistory(r)); setErr(null); } }).catch((e) => { if (live) setErr(msg(e)); });
    return () => { live = false; };
  }, [refreshKey]);
  if (err) return <p className="warn" role="alert">{err}</p>;
  if (!rows) return null;
  return (
    <section className="history-box" aria-label={t("Scan history")}>
      <h2>{t("Scan history")}</h2>
      <p className="muted">{t("Each scan of these same folders, newest first, compared with the scan before it.")}</p>
      {rows.length === 0 && <p className="muted">{t("No scans on record yet.")}</p>}
      <ul className="pack-list">
        {rows.slice(0, 20).map((r, i) => {
          const arch = historyArchivedLine(r);
          return (
            <li key={`${r.taken_at}-${i}`}>
              <div>
                <strong>{new Date(r.taken_at * 1000).toLocaleString(dateLocale())}</strong>
                <span className="muted"> · {t("{files} files, {size}", { files: num(r.files), size: humanBytes(r.bytes) })}{r.wasted > 0 ? " · " + t("duplicates {size}", { size: humanBytes(r.wasted) }) : ""}</span>
                <div>{historyLine(r)}</div>
                {arch && <div className="muted">{arch}</div>}
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** Save part of the last scan as a spreadsheet file or a short text summary. The place is chosen in the system's own save window. */
export function ExportBar() {
  const [busy, setBusy] = useState<string | null>(null);
  const [saved, setSaved] = useState<{ path: string; truncated: boolean } | null>(null);
  const [err, setErr] = useState<string | null>(null);
  async function go(kind: string) {
    setBusy(kind); setErr(null); setSaved(null);
    try {
      const r = (await invoke("export_report", { kind })) as { path?: string; truncated?: boolean } | null;
      if (r && typeof r.path === "string") setSaved({ path: r.path, truncated: r.truncated === true });
    } catch (e) { setErr(msg(e)); } finally { setBusy(null); }
  }
  const b = (kind: string, label: string) => <button key={kind} onClick={() => go(kind)} disabled={busy !== null}>{busy === kind ? t("Saving…") : label}</button>;
  return (
    <section className="export-bar" aria-label={t("Save a report")}>
      <h2>{t("Save a report")}</h2>
      <p className="muted">{t("Saves file names, sizes and dates only, never what is inside the files. You choose where it goes, and an existing file is never replaced.")}</p>
      <div className="row">
        {b("duplicates", t("Duplicates (CSV)"))}
        {b("large", t("Large files (CSV)"))}
        {b("folders", t("Biggest folders (CSV)"))}
        {b("summary", t("Short summary (text)"))}
      </div>
      {saved && <p className="ok" role="status"><T k="Saved to <code>{path}</code>" vars={{ path: saved.path }} />{saved.truncated ? " " + t("The list was cut at the limit.") : ""}</p>}
      {err && <p className="warn" role="alert">{err}</p>}
    </section>
  );
}
