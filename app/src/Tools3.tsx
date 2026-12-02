import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { useInfo, useShort } from "./InfoContext";
import { fileManagerName } from "./appInfo";
import { humanBytes, plural } from "./home";
import {
  asList, withLists, RISK_LABEL, backupHeadline, dims, groupFindings, imageGroupLabel, imageGroupSavings, imageHeadline, leakHeadline,
  profileLine, profileProblem, SCHEDULE_LABEL,
  type BackupItem, type ImageReport, type LeakReport, type ProfileView, type Schedule, type Settings,
} from "./v3";

const msg = (e: unknown) => String(e instanceof Error ? e.message : e).replace(/^Error:\s*/, "");

/** "Is this only on this laptop?": one line per project with the reasons. */
export function BackupTab() {
  const short = useShort();
  const [items, setItems] = useState<BackupItem[] | null>(null);
  const [shownItems, setShownItems] = useShown(String(items?.length ?? 0) + "|" + String(items?.[0]?.path));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  async function run() {
    setBusy(true); setErr(null);
    try { setItems(asList<BackupItem>(await invoke("backup_check_run"))); } catch (e) { setErr(msg(e)); } finally { setBusy(false); }
  }
  return (
    <>
      <p className="muted">For each project from your last scan: is there a copy somewhere else, and is the latest work in it? It uses Git's own records and the folder the project lives in. It cannot see Time Machine, external drives or company backups, so it reports what it <em>found</em>, not whether you are "backed up".</p>
      <div className="row"><button className="primary" onClick={run} disabled={busy}>{busy ? "Checking…" : items ? "Check again" : "Check my projects"}</button></div>
      {err && <p className="error" role="alert">{err}</p>}
      {items && (
        <>
          <p role="status">{backupHeadline(items)}</p>
          {visibleSlice(items, shownItems).map((i) => (
            <div className="project" key={i.path}>
              <div className="project-h"><strong>{i.name}</strong><span className={`tag risk-${i.risk}`}>{RISK_LABEL[i.risk]}</span></div>
              <div className="mono project-path">{short(i.path)}</div>
              {i.reasons.map((r) => <div key={r} className={i.risk === "at_risk" ? "warn" : "muted"}>{r}</div>)}
            </div>
          ))}
          <MoreBar shown={shownItems} total={items.length} setShown={setShownItems} />
        </>
      )}
    </>
  );
}

/** Look-alike pictures. Suggests only; archiving goes through the normal preview. */
export function ImagesTab({ onArchive, selected, toggle, onShown }: { onArchive: () => void; selected: Set<string>; toggle: (p: string) => void; onShown: (paths: string[]) => void }) {
  const short = useShort();
  const [rep, setRep] = useState<ImageReport | null>(null);
  const [shownGroups, setShownGroups] = useShown(String(rep?.groups.length ?? 0) + "|" + String(rep?.groups[0]?.members[0]?.path));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const [strict, setStrict] = useState(false);
  // Tell the page which pictures are on screen, so its "hidden by the filter" notice is accurate.
  useEffect(() => { onShown(rep ? rep.groups.flatMap((g) => g.members.map((m) => m.path)) : []); return () => onShown([]); }, [rep]); // eslint-disable-line react-hooks/exhaustive-deps
  async function run() {
    setBusy(true); setErr(null);
    try { setRep(withLists<ImageReport>(await invoke("images_find", { maxDistance: strict ? 0 : null }), ["groups"], ["images_checked", "images_unreadable", "images_unsupported", "images_flat"])); }
    catch (e) { setErr(String(e).includes("cancelled") ? "Cancelled. Pictures already checked were saved, so the next run is faster." : msg(e)); }
    finally { setBusy(false); }
  }
  async function cancel() { try { await invoke("scan_cancel"); } catch { /* ignore */ } }
  return (
    <>
      <p className="muted">Finds the same picture saved twice, at another size, or re-compressed. These are <strong>candidates</strong>: look at them before you archive anything. The biggest file of each group is listed first.</p>
      <div className="row">
        <button className="primary" onClick={run} disabled={busy}>{busy ? "Looking at pictures…" : rep ? "Look again" : "Find look-alike pictures"}</button>
        {busy && <button className="danger" onClick={cancel}>Cancel</button>}
        <label className="check"><input type="checkbox" checked={strict} onChange={(e) => setStrict(e.target.checked)} disabled={busy} /> Only pictures that look identical</label>
      </div>
      {err && <p className="error" role="alert">{err}</p>}
      {rep && (
        <>
          <p role="status">{imageHeadline(rep)}</p>
          {(rep.images_unreadable > 0 || rep.images_flat > 0 || rep.images_unsupported > 0) && (
            <p className="muted">{rep.images_unreadable > 0 && `${plural(rep.images_unreadable, "picture")} could not be read (damaged or too large). `}{rep.images_unsupported > 0 && `${plural(rep.images_unsupported, "photo")} in HEIC or camera RAW formats were not checked (not supported yet). `}{rep.images_flat > 0 && `${plural(rep.images_flat, "blank picture")} skipped.`}</p>
          )}
          {rep.truncated && <p className="muted">More groups exist than are shown.</p>}
          {visibleSlice(rep.groups, shownGroups).map((g, gi) => (
            <div className="card" key={gi}>
              <div className="card-h">{imageGroupLabel(g)} <span className="muted">· {plural(g.members.length, "picture")} · extra copies {humanBytes(imageGroupSavings(g))}</span></div>
              {g.members.map((m, mi) => (
                <label className="row-item" key={m.path}>
                  {mi === 0
                    ? <span className="tag keep" title="Largest file of the group">biggest</span>
                    : <input type="checkbox" checked={selected.has(m.path)} onChange={() => toggle(m.path)} aria-label={`Select ${m.path}`} />}
                  <span className="mono path" title={m.path}>{short(m.path)}</span>
                  <span className="muted">{dims(m)} · {humanBytes(m.size)}</span>
                </label>
              ))}
            </div>
          ))}
          <MoreBar shown={shownGroups} total={rep.groups.length} setShown={setShownGroups} />
          {selected.size > 0 && <p><button className="linklike" onClick={onArchive}>Preview archiving the {selected.size} selected</button></p>}
        </>
      )}
    </>
  );
}

/** The opt-in secret check for one project. Off until the user confirms in a native window. */
export function LeaksBox({ projectPath }: { projectPath: string }) {
  const short = useShort();
  const { os } = useInfo();
  const [open, setOpen] = useState(false);
  const [rep, setRep] = useState<LeakReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  async function run() {
    setBusy(true); setErr(null); setRep(null);
    try { setRep(withLists<LeakReport>(await invoke("secret_check", { path: projectPath }), ["findings"], ["files_checked", "files_skipped"])); }
    catch (e) { setErr(String(e).includes("cancelled") ? "Cancelled." : msg(e)); }
    finally { setBusy(false); }
  }
  async function cancel() { try { await invoke("scan_cancel"); } catch { /* ignore */ } }
  if (!open) return <button onClick={() => setOpen(true)}>Check for secrets</button>;
  const groups = rep ? groupFindings(rep.findings) : [];
  return (
    <div className="leaks">
      <div className="row">
        <button className="primary" onClick={run} disabled={busy}>{busy ? "Reading files…" : "Run the secret check"}</button>
        {busy && <button className="danger" onClick={cancel}>Cancel</button>}
        <button className="linklike" onClick={() => { setOpen(false); setRep(null); setErr(null); }}>Close</button>
      </div>
      {err && <p className="warn" role="alert">{err}</p>}
      {rep && (
        <>
          <p role="status">{leakHeadline(rep)}</p>
          {groups.map((g) => (
            <div key={g.path} className="leak-file">
              <div className="mono path" title={g.path}>{short(g.path)}</div>
              {g.items.map((f) => <div key={f.line} className="warn">line {f.line}: {f.kind}</div>)}
            </div>
          ))}
          {groups.length > 0 && <p className="muted">Open the file in your editor at that line ({fileManagerName(os)} shows where it is). Add <span className="mono">nexus-ignore</span> to a line you know is fine.</p>}
        </>
      )}
    </div>
  );
}

/** Settings: the two switches, in plain words. */
export function SettingsBox() {
  const [s, setS] = useState<Settings | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => { invoke("settings_get").then((v) => { const t = v as Partial<Settings> | null; if (t && typeof t === "object") setS({ secret_scan_enabled: t.secret_scan_enabled === true, weekly_summary_enabled: t.weekly_summary_enabled === true, last_summary_week: typeof t.last_summary_week === "number" ? t.last_summary_week : null }); else setErr("Could not read the settings."); }).catch(() => setErr("Could not read the settings.")); }, []);
  async function secret(on: boolean) {
    setErr(null); setNote(null);
    try {
      const r = (await invoke("settings_set_secret_scan", { enabled: on })) as Partial<Settings> | null;
      // trust only a clear "true"; anything else leaves the box showing OFF
      setS((cur) => (cur ? { ...cur, secret_scan_enabled: !!r && r.secret_scan_enabled === true } : cur));
    } catch (e) { setNote(msg(e)); }
  }
  async function summary(on: boolean) {
    setErr(null); setNote(null);
    try { const r = (await invoke("settings_set_summary", { enabled: on })) as Partial<Settings> | null; setS((cur) => (cur ? { ...cur, weekly_summary_enabled: !!r && r.weekly_summary_enabled === true } : cur)); } catch (e) { setErr(msg(e)); }
  }
  if (!s) return err ? <p className="warn" role="alert">{err}</p> : null;
  return (
    <section className="settings" aria-label="Settings">
      <h3>Settings</h3>
      <div className="setting">
        <label>
          <input type="checkbox" checked={s.secret_scan_enabled} onChange={(e) => secret(e.target.checked)} />
          <strong> Allow the secret check to read file text</strong>
        </label>
        <p className="muted">Off by default. When on, you can check one project for passwords, keys and tokens before you push it. It reads the text of that project's files, shows only the file, the line and the kind, and never shows or saves the secret. Nothing leaves this computer. Turning it on asks you to confirm in a separate window.</p>
        <p className={s.secret_scan_enabled ? "warn" : "muted"} role="status">{s.secret_scan_enabled ? "On: the Projects tab shows a “Check for secrets” button." : "Off: NEXUS reads only file names, sizes and dates."}</p>
      </div>
      <div className="setting">
        <label>
          <input type="checkbox" checked={s.weekly_summary_enabled} onChange={(e) => summary(e.target.checked)} />
          <strong> Weekly summary notification</strong>
        </label>
        <p className="muted">Off by default. Once a week, while NEXUS is open or in the menu bar, a short notification: work that exists only on this computer, files waiting for your rules, a full disk. Nothing is shown when there is nothing to say.</p>
      </div>
      {note && <p className="muted" role="status">{note}</p>}
      {err && <p className="warn" role="alert">{err}</p>}
    </section>
  );
}

/** Saved sets of folders, scanned in one click and optionally re-scanned on a schedule. */
export function ProfilesBox({ currentFolders, onScan, busy }: { currentFolders: string[]; onScan: (name: string) => void; busy: boolean }) {
  const [list, setList] = useState<ProfileView[]>([]);
  const [name, setName] = useState("");
  const [schedule, setSchedule] = useState<Schedule>("off");
  const [err, setErr] = useState<string | null>(null);
  const now = Math.floor(Date.now() / 1000);
  useEffect(() => { invoke("profiles_get").then((v) => setList(asList<ProfileView>(v))).catch(() => {}); }, [busy]);
  async function save() {
    const why = profileProblem(name, currentFolders);
    if (why) { setErr(why); return; }
    setErr(null);
    try { setList(asList<ProfileView>(await invoke("profiles_save", { name, folders: currentFolders, schedule }))); setName(""); }
    catch (e) { setErr(msg(e)); }
  }
  async function del(n: string) {
    try { setList(asList<ProfileView>(await invoke("profiles_delete", { name: n }))); } catch (e) { setErr(msg(e)); }
  }
  return (
    <section className="profiles" aria-label="Scan profiles">
      <h3>Profiles</h3>
      <p className="muted">Save the folders above as a profile to scan them in one click. A scheduled profile is re-scanned in the background while NEXUS is running; scanning only reads.</p>
      {list.length === 0 && <p className="muted">No profiles yet.</p>}
      <ul className="pack-list">
        {list.map((p) => (
          <li key={p.name}>
            <div><strong>{p.name}</strong> <span className="tag">{SCHEDULE_LABEL[p.schedule]}</span>
              <div className="muted">{profileLine(p, now)}</div></div>
            <div className="row">
              <button onClick={() => onScan(p.name)} disabled={busy || p.missing.length === p.folders.length}>Scan</button>
              <button className="linklike" onClick={() => del(p.name)} aria-label={`Delete profile ${p.name}`}>Delete</button>
            </div>
          </li>
        ))}
      </ul>
      <div className="row">
        <input className="search" placeholder="Profile name" aria-label="Profile name" value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
        <select value={schedule} onChange={(e) => setSchedule(e.target.value as Schedule)} aria-label="Schedule">
          {(Object.keys(SCHEDULE_LABEL) as Schedule[]).map((k) => <option key={k} value={k}>{SCHEDULE_LABEL[k]}</option>)}
        </select>
        <button onClick={save} disabled={currentFolders.length === 0}>Save the {currentFolders.length || ""} folder{currentFolders.length === 1 ? "" : "s"} above</button>
      </div>
      {err && <p className="warn" role="alert">{err}</p>}
    </section>
  );
}
