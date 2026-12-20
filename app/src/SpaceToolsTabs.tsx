import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { useShort } from "./InfoContext";
import { humanBytes } from "./home";
import { agoLabel } from "./hub";
import { num, t, T, tb, tp } from "./i18n";
import { asDiskMap, asTidy, boxStrength, breadcrumb, mapHeadline, parentWithin, sharePercent, tidyHeadline, tidyKindLabel, tidyNote, type DiskMapView, type TidyReport } from "./spaceTools";

const msg = (e: unknown) => tb(String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, ""));
const cancelled = (e: unknown) => String(e).includes("cancelled");
async function cancel() { try { await invoke("scan_cancel"); } catch { /* ignore */ } }

/** Empty folders, empty files and broken links. A list and nothing more: removing anything is for your file manager. */
export function TidyTab() {
  const short = useShort();
  const [rep, setRep] = useState<TidyReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [shown, setShown] = useShown(String(rep?.items.length ?? 0) + "|" + String(rep?.items[0]?.path));
  const now = Math.floor(Date.now() / 1000);

  async function run() {
    setBusy(true); setErr(null);
    try {
      const r = asTidy(await invoke("tidy_find"));
      if (r) setRep(r); else setErr(t("NEXUS could not read the answer. Nothing was changed."));
    } catch (e) { setErr(cancelled(e) ? t("Cancelled. Nothing was changed.") : msg(e)); } finally { setBusy(false); }
  }
  const rows = visibleSlice(rep?.items ?? [], shown);
  return (
    <>
      <p className="muted"><T k="Folders with nothing in them, files with nothing in them, and links that point at something that is gone. <b>NEXUS only lists them</b>: it never removes anything. A folder that holds a link, a project's <code>.git</code> or <code>node_modules</code>, or a folder it could not read is never called empty." /></p>
      <div className="row">
        <button className="primary" onClick={run} disabled={busy}>{busy ? t("Looking…") : rep ? t("Look again") : t("Find things to tidy")}</button>
        {busy && <button className="danger" onClick={cancel}>{t("Cancel")}</button>}
      </div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && <p role="status"><strong>{tidyHeadline(rep)}</strong></p>}
      {rows.map((i) => (
        <div className="card" key={i.kind + "|" + i.path}>
          <div className="card-h">{tidyKindLabel(i.kind)} {i.modified !== null && <span className="muted">· {t("changed {when}", { when: agoLabel(i.modified, now) })}</span>}</div>
          <div className="mono path" title={i.path}>{short(i.path)}</div>
          <div className="muted">{tidyNote(i)}</div>
          {i.kind === "broken_link" && i.target && <div className="muted">{t("It points at:")} <span className="mono path">{i.target}</span></div>}
        </div>
      ))}
      {rep && <MoreBar shown={shown} total={rep.items.length} setShown={setShown} />}
      {rep && rep.unreadable_folders.length > 0 && <p className="warn">{tp("{n} folder could not be read.|{n} folders could not be read.", rep.unreadable_folders.length)}</p>}
    </>
  );
}

/** What is taking the space: a treemap of one folder from the last scan, click a box to look inside. */
export function DiskMapTab() {
  const short = useShort();
  const [m, setM] = useState<DiskMapView | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [focus, setFocus] = useState<number | null>(null);
  const alive = useRef(true);
  const seq = useRef(0);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  async function open(folder: string | null) {
    const mine = ++seq.current;
    setBusy(true); setErr(null);
    try {
      const r = asDiskMap(await invoke("disk_map_get", folder ? { folder } : {}));
      // Only the newest answer is shown: a slow reply must not replace a newer one.
      if (!alive.current || mine !== seq.current) return;
      if (r) { setM(r); setFocus(null); } else setErr(t("NEXUS could not read the answer. Nothing was changed."));
    } catch (e) { if (alive.current && mine === seq.current) setErr(msg(e)); } finally { if (mine === seq.current) setBusy(false); }
  }
  useEffect(() => { void open(null); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const biggest = m && m.entries.length ? m.entries[0].bytes : 0;
  const trail = m ? breadcrumb(m.folder, m.roots) : [];
  const up = m ? parentWithin(m.folder, m.roots) : null;
  return (
    <>
      <p className="muted">{t("Where the space went, from your last scan. Click a folder to look inside it. This only shows sizes: nothing is changed.")}</p>
      {err && <p className="error" role="alert">{err}</p>}
      {m && (
        <>
          <nav className="crumbs" aria-label={t("Folder path")}>
            {m.roots.length > 1 && <button className="linklike" onClick={() => open(null)}>{t("Scanned folders")}</button>}
            {trail.map((c, i) => (
              <span key={c.path}>
                {i > 0 || m.roots.length > 1 ? <span className="sep" aria-hidden="true">/</span> : null}
                {i === trail.length - 1 ? <strong aria-current="location">{c.label}</strong> : <button className="linklike" onClick={() => open(c.path)}>{c.label}</button>}
              </span>
            ))}
            {up && <button className="link" onClick={() => open(up)}>{t("Up one folder")}</button>}
          </nav>
          <p role="status"><strong>{mapHeadline(m, humanBytes)}</strong></p>
          {m.entries.length > 0 && (
            <div className="treemap" role="list" aria-label={t("Folders and files, biggest first")} aria-busy={busy}>
              {m.entries.map((e, i) => {
                const b = m.boxes[i];
                if (!b || b.w < 0.05 || b.h < 0.05) return null;
                const label = `${e.name}, ${humanBytes(e.bytes)}, ${sharePercent(e.bytes, m.total_bytes)}`;
                return (
                  <button
                    key={e.path} role="listitem" className={`tm-box${e.is_folder ? " folder" : ""}${focus === i ? " on" : ""}`} title={`${e.path}\n${humanBytes(e.bytes)}`}
                    style={{ left: `${b.x}%`, top: `${b.y}%`, width: `${b.w}%`, height: `${b.h}%`, ["--s" as string]: boxStrength(e.bytes, biggest) }}
                    aria-label={e.is_folder ? t("{item}. Open this folder.", { item: label }) : label}
                    onMouseEnter={() => setFocus(i)} onFocus={() => setFocus(i)} onMouseLeave={() => setFocus(null)}
                    onClick={() => { if (e.is_folder) void open(e.path); }} disabled={!e.is_folder}
                  >
                    {b.w > 9 && b.h > 7 && <><span className="tm-name">{e.name}</span><span className="tm-size">{humanBytes(e.bytes)}</span></>}
                  </button>
                );
              })}
            </div>
          )}
          {m.entries.length > 0 && (
            <ol className="tm-list" aria-label={t("The same, as a list")}>
              {m.entries.map((e) => (
                <li key={e.path} className="row-item">
                  {e.is_folder
                    ? <button className="linklike mono path" title={e.path} onClick={() => open(e.path)}>{e.name}/</button>
                    : <span className="mono path" title={e.path}>{e.name}</span>}
                  <span className="muted">{humanBytes(e.bytes)} · {sharePercent(e.bytes, m.total_bytes)}{e.is_folder ? ` · ${tp("{n} file|{n} files", e.files)}` : ""}</span>
                </li>
              ))}
              {m.other_count > 0 && <li className="row-item muted"><span>{tp("…and {n} smaller entry|…and {n} smaller entries", m.other_count)}</span><span>{humanBytes(m.other_bytes)}</span></li>}
            </ol>
          )}
          <p className="muted mono path" title={m.folder}>{short(m.folder)} · {num(m.total_files)}</p>
        </>
      )}
      {!m && busy && <p className="muted" role="status">{t("Looking…")}</p>}
    </>
  );
}
