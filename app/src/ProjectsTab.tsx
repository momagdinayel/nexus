import { useEffect, useState } from "react";
import { MoreBar, useShown } from "./Paged";
import { visibleSlice } from "./paging";
import { LeaksBox } from "./ChecksTabs";
import { countFrom } from "./checks";
import { invoke } from "@tauri-apps/api/core";
import { useInfo, useShort } from "./InfoContext";
import { fileManagerName } from "./appInfo";
import { t, tb, tp } from "./i18n";
import { changedLabel, gitLabel, repeatsOf, sortProjects, type Opener, type ProjectCard, type RepeatedProject } from "./hub";

type Changes = { state: "checking" } | { state: "done"; changed: number } | { state: "error"; message: string };

const PINNED = "Pinned. It now shows on Home.";
const msg = (e: unknown) => tb((e instanceof Error ? e.message : String(e)).replace(/^Error:\s*/, ""));

export function ProjectsTab({ projects, repeated, match, focus }: {
  projects: ProjectCard[]; repeated: RepeatedProject[]; match: (parts: string[]) => boolean; focus: string | null;
}) {
  const short = useShort();
  const { os } = useInfo();
  const [changes, setChanges] = useState<Record<string, Changes>>({});
  const [note, setNote] = useState<Record<string, string>>({});
  // The secret check is offered only while the user has switched it on (the backend checks again).
  const [secretOn, setSecretOn] = useState(false);
  useEffect(() => { invoke("settings_get").then((s) => setSecretOn(!!s && (s as { secret_scan_enabled?: unknown }).secret_scan_enabled === true)).catch(() => setSecretOn(false)); }, []);
  const now = Math.floor(Date.now() / 1000);

  async function open(p: ProjectCard, opener: Opener) {
    setNote((n) => ({ ...n, [p.path]: "" }));
    try { await invoke("project_open", { path: p.path, opener }); }
    catch (e) { setNote((n) => ({ ...n, [p.path]: msg(e) })); }
  }
  async function pin(p: ProjectCard) {
    try { await invoke("pins_add_project", { path: p.path }); setNote((n) => ({ ...n, [p.path]: PINNED })); }
    catch (e) { setNote((n) => ({ ...n, [p.path]: msg(e) })); }
  }
  async function check(p: ProjectCard) {
    setChanges((c) => ({ ...c, [p.path]: { state: "checking" } }));
    try {
      const n = countFrom(await invoke("project_changes", { path: p.path }), "changed");
      setChanges((c) => ({ ...c, [p.path]: n === null ? { state: "error", message: t("NEXUS could not read the answer. Nothing was changed.") } : { state: "done", changed: n } }));
    } catch (e) {
      setChanges((c) => ({ ...c, [p.path]: { state: "error", message: msg(e) } }));
    }
  }

  const shown = sortProjects(projects).filter((p) => match([p.path, p.name]));
  // Quick search can jump to a project far down the list: draw down to it.
  const focusAt = focus ? shown.findIndex((p) => p.path === focus) : -1;
  const [drawn, setDrawn] = useShown(projects.length + "|" + shown.length, focusAt >= 0 ? focusAt : null);
  // Arriving from quick search: scroll to that project and mark it, once its row is drawn.
  const focusDrawn = focusAt >= 0 && focusAt < drawn;
  useEffect(() => {
    if (!focus || !focusDrawn) return;
    const el = document.querySelector<HTMLElement>(`[data-project="${CSS.escape(focus)}"]`);
    el?.scrollIntoView({ block: "center" });
    el?.focus();
  }, [focus, focusDrawn]);
  return (
    <>
      <p className="muted">{t("Most recently changed first. “Last changed” ignores build output and dependency folders. Opening a project starts your own editor or terminal; NEXUS never changes a project.")}</p>
      {projects.length === 0 && <p className="muted">{t("No projects found in the scanned folders.")}</p>}
      {visibleSlice(shown, drawn).map((p) => {
        const rep = repeatsOf(p, repeated);
        const c = changes[p.path];
        return (
          <div className={p.path === focus ? "project focused" : "project"} key={p.path} data-project={p.path} tabIndex={-1}>
            <div className="project-h">
              <strong>{p.name}</strong>
              {p.stack.map((s) => <span className="tag" key={s}>{s}</span>)}
              <span className="muted">{changedLabel(p.last_modified, now)}</span>
            </div>
            <div className="mono project-path">{short(p.path)}</div>
            <div className="project-git">
              <span className={p.has_git ? "" : "warn"}>{gitLabel(p)}</span>
              {p.remote && <span className="mono muted" title={t("Credentials, if the URL had any, are hidden")}>{p.remote}</span>}
            </div>
            {secretOn && <div className="project-actions"><LeaksBox projectPath={p.path} /></div>}
            {rep && (
              <div className="skipped">
                <strong>{t("Same name in {n} places.", { n: rep.paths.length })}</strong> {t("These may be copies of one project (or unrelated folders that share a name):")}
                <ul>{rep.paths.map((x) => <li className="mono" key={x}>{short(x)}</li>)}</ul>
              </div>
            )}
            <div className="project-actions">
              <button onClick={() => open(p, "vscode")}>VS Code</button>
              <button onClick={() => open(p, "intellij")}>IntelliJ</button>
              <button onClick={() => open(p, "terminal")}>{t("Terminal")}</button>
              <button onClick={() => open(p, "file_manager")}>{fileManagerName(os)}</button>
              <button onClick={() => pin(p)}>{t("Pin")}</button>
              {p.has_git && <button onClick={() => check(p)} disabled={c?.state === "checking"}>{t("Check changes")}</button>}
              {c?.state === "checking" && <span className="muted">{t("checking…")}</span>}
              {c?.state === "done" && <span className={c.changed ? "warn" : "muted"}>{c.changed ? tp("{n} file with uncommitted changes|{n} files with uncommitted changes", c.changed) : t("no uncommitted changes")}</span>}
              {c?.state === "error" && <span className="warn">{c.message}</span>}
              {note[p.path] && <span className={note[p.path] === PINNED ? "muted" : "warn"} role="status">{note[p.path] === PINNED ? t(PINNED) : note[p.path]}</span>}
            </div>
          </div>
        );
      })}
      <MoreBar shown={drawn} total={shown.length} setShown={setDrawn} />
    </>
  );
}
