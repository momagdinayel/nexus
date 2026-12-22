import { t, tp } from "./i18n";
import { agoLabel, sortProjects, type ProjectCard } from "./hub";

export interface HomeSummary {
  archive: { batches: number; files_in_archive: number; bytes_in_archive: number; last_batch_at: number | null; last_label: string | null };
  archive_dir: string;
  pending_files: number;
  pending_bytes: number;
  watching: number;
  problems: string[];
}

const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);

/** The Home summary exactly as the screen needs it, whatever came back: every number is a number,
 *  every list is a list. `null` means "not an object at all", so the screen shows "could not read". */
export function sanitizeHome(v: unknown): HomeSummary | null {
  if (v === null || typeof v !== "object" || Array.isArray(v)) return null;
  const o = v as Record<string, unknown>;
  const a = (o.archive && typeof o.archive === "object" ? o.archive : {}) as Record<string, unknown>;
  return {
    archive: {
      batches: num(a.batches), files_in_archive: num(a.files_in_archive), bytes_in_archive: num(a.bytes_in_archive),
      last_batch_at: typeof a.last_batch_at === "number" ? a.last_batch_at : null,
      last_label: typeof a.last_label === "string" ? a.last_label : null,
    },
    archive_dir: typeof o.archive_dir === "string" ? o.archive_dir : "",
    pending_files: num(o.pending_files), pending_bytes: num(o.pending_bytes), watching: num(o.watching),
    problems: Array.isArray(o.problems) ? o.problems.filter((p): p is string => typeof p === "string") : [],
  };
}

export const plural = (n: number, one: string, many = one + "s") => `${n.toLocaleString()} ${n === 1 ? one : many}`;

export function humanBytes(n: number): string {
  const u = ["B", "KB", "MB", "GB", "TB", "PB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toFixed(i ? 1 : 0)} ${u[i]}`;
}

/** The "rules" line. Says plainly when nothing is switched on, instead of "0 waiting". */
export function rulesLine(h: HomeSummary): { text: string; action: boolean } {
  if (h.problems.length > 0) return { text: t("Your rules have a problem, so nothing is being checked."), action: true };
  if (h.watching === 0) return { text: t("No auto-organize rules are switched on."), action: true };
  if (h.pending_files === 0) return { text: t("Nothing is waiting. {folders} watched.", { folders: tp("{n} folder|{n} folders", h.watching) }), action: false };
  return { text: t("{files} ({size}) waiting to be organized.", { files: tp("{n} file|{n} files", h.pending_files), size: humanBytes(h.pending_bytes) }), action: true };
}

/** The "archive" line, from what the journals say is still in it. */
export function archiveLine(h: HomeSummary, now: number): string {
  const a = h.archive;
  if (a.batches === 0) return t("Nothing archived yet.");
  const held = a.files_in_archive === 0
    ? t("Everything archived has been restored.")
    : t("{files} ({size}) in the archive.", { files: tp("{n} file|{n} files", a.files_in_archive), size: humanBytes(a.bytes_in_archive) });
  const last = a.last_batch_at != null
    ? " " + (a.last_label ? t("Last move {when}: {what}.", { when: agoLabel(a.last_batch_at, now), what: a.last_label }) : t("Last move {when}.", { when: agoLabel(a.last_batch_at, now) }))
    : "";
  return held + last;
}

/** The few projects worth a glance on Home: newest first, at most `n`. */
export function recentProjects(list: ProjectCard[], n = 5): ProjectCard[] {
  return sortProjects(list).slice(0, Math.max(0, n));
}

export interface CleanRow { id: "dupes" | "old"; bytes: number; count: number }
export interface CleanSummary { rows: CleanRow[]; total: number }

/** What a scan found that could be archived, as at most two rows with sizes. Files that sit in a
 *  duplicate group are not counted again under "old", so the total is never more than the truth. */
export function cleanSummary(
  groups: { paths: string[]; wasted_bytes: number; noise: boolean }[],
  old: { files: { path: string; size: number }[] } | null,
): CleanSummary {
  const real = groups.filter((g) => !g.noise && Number.isFinite(g.wasted_bytes) && g.wasted_bytes > 0);
  const inGroups = new Set(real.flatMap((g) => g.paths));
  const rows: CleanRow[] = [];
  const dupBytes = real.reduce((s, g) => s + g.wasted_bytes, 0);
  if (dupBytes > 0) rows.push({ id: "dupes", bytes: dupBytes, count: real.length });
  const oldOnly = (old?.files ?? []).filter((f) => !inGroups.has(f.path) && Number.isFinite(f.size) && f.size > 0);
  const oldBytes = oldOnly.reduce((s, f) => s + f.size, 0);
  if (oldOnly.length > 0) rows.push({ id: "old", bytes: oldBytes, count: oldOnly.length });
  return { rows, total: dupBytes + oldBytes };
}

/** Tabs that stay on the bar; everything else is under "More tools". */
export const MAIN_TABS = ["home", "dupes", "old", "archive", "history"] as const;
export const isMainTab = (id: string): boolean => (MAIN_TABS as readonly string[]).includes(id);
