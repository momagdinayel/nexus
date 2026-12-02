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
  if (h.problems.length > 0) return { text: "Your rules have a problem, so nothing is being checked.", action: true };
  if (h.watching === 0) return { text: "No auto-organize rules are switched on.", action: true };
  if (h.pending_files === 0) return { text: `Nothing is waiting. ${plural(h.watching, "folder")} watched.`, action: false };
  return { text: `${plural(h.pending_files, "file")} (${humanBytes(h.pending_bytes)}) waiting to be organized.`, action: true };
}

/** The "archive" line, from what the journals say is still in it. */
export function archiveLine(h: HomeSummary, now: number): string {
  const a = h.archive;
  if (a.batches === 0) return "Nothing archived yet.";
  const held = a.files_in_archive === 0
    ? "Everything archived has been restored."
    : `${plural(a.files_in_archive, "file")} (${humanBytes(a.bytes_in_archive)}) in the archive.`;
  const last = a.last_batch_at != null
    ? ` Last move ${agoLabel(a.last_batch_at, now)}${a.last_label ? `: ${a.last_label}` : ""}.`
    : "";
  return held + last;
}

/** The few projects worth a glance on Home: newest first, at most `n`. */
export function recentProjects(list: ProjectCard[], n = 5): ProjectCard[] {
  return sortProjects(list).slice(0, Math.max(0, n));
}
