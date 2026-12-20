import { t, tb, tp } from "./i18n";
import { humanBytes } from "./home";
import { agoLabel } from "./hub";

export interface Hit { path: string; size: number; mtime: number; score: number }
export interface SearchResult { files: Hit[]; projects: { name: string; path: string; stack: string[]; has_git: boolean }[] }
export type DiskLevel = "ok" | "low" | "critical" | "unknown";
export interface DiskStatus { total: number; free: number; level: DiskLevel }
export interface FolderSize { path: string; bytes: number; files: number }
export interface FolderGrowth { path: string; from: number; to: number }
export interface ChangeReport {
  since: number | null; new_large: [string, number][]; gone_large: number;
  grown: FolderGrowth[]; files_delta: number; bytes_delta: number; wasted_delta: number;
}
export interface PinView { path: string; exists: boolean }
export interface Hygiene { path: string; changed: number | null; unpushed: number | null; problem: string | null }
export interface HygieneReport { items: Hygiene[]; unusual: { path: string; why: string }[] }
export interface BatchInfo { batch_id: string; created_at: number; label: string | null; files: number; bytes: number; undone: boolean }
export interface PackInfo { id: string; title: string; about: string; rules: number }
export interface DiffLine { kind: "same" | "removed" | "added" | "gap"; text: string }
export interface Comparison {
  a: { size: number; mtime: number | null }; b: { size: number; mtime: number | null };
  identical: boolean; diff: DiffLine[] | null; truncated: boolean; reason: string | null;
}
export interface UpdateInfo { current: string; latest: string | null; newer: boolean; is_beta: boolean; no_stable: boolean; page: string; message: string }

/** Disk line for Home. Honest about "unknown" instead of implying all is fine. */
export function diskLine(d: DiskStatus): { text: string; level: DiskLevel } {
  if (d.level === "unknown" || d.total === 0) return { text: t("Free disk space could not be read."), level: "unknown" };
  const pct = Math.round((d.free / d.total) * 100);
  const base = t("{free} free of {total} ({pct}%)", { free: humanBytes(d.free), total: humanBytes(d.total), pct });
  if (d.level === "critical") return { text: t("Disk almost full: {info}.", { info: base }), level: "critical" };
  if (d.level === "low") return { text: t("Disk getting full: {info}.", { info: base }), level: "low" };
  return { text: `${base}.`, level: "ok" };
}

/** A signed size: "+1.2 GB", "−300 MB", "no change". */
export function signedBytes(n: number): string {
  if (n === 0) return t("no change");
  return `${n > 0 ? "+" : "−"}${humanBytes(Math.abs(n))}`;
}

/** The "since last scan" summary, as short plain sentences. Empty when there is nothing to say. */
export function changeLines(c: ChangeReport, now: number): string[] {
  if (c.since == null) return [];
  const out: string[] = [];
  const when = agoLabel(c.since, now);
  if (c.new_large.length > 0) out.push(t("{files} since the last scan ({when}).", { files: tp("{n} new large file|{n} new large files", c.new_large.length), when }));
  if (c.grown.length > 0) out.push(tp("{n} folder grew by 100 MB or more.|{n} folders grew by 100 MB or more.", c.grown.length));
  if (c.wasted_delta > 0) out.push(t("Duplicate copies now take {size} more.", { size: signedBytes(c.wasted_delta) }));
  if (c.wasted_delta < 0) out.push(t("Duplicate copies take {size} less than before.", { size: signedBytes(c.wasted_delta) }));
  if (out.length === 0) out.push(t("Nothing big changed since the last scan ({when}).", { when }));
  return out;
}

/** One project row for the hygiene table. `null` counts mean "not known", never zero. */
export function hygieneText(h: Hygiene): string {
  if (h.problem) return tb(h.problem);
  const parts: string[] = [];
  if (h.changed != null) parts.push(h.changed === 0 ? t("no uncommitted changes") : tp("{n} file with uncommitted changes|{n} files with uncommitted changes", h.changed));
  if (h.unpushed != null) parts.push(h.unpushed === 0 ? t("nothing unpushed") : tp("{n} commit not pushed|{n} commits not pushed", h.unpushed));
  else parts.push(t("no upstream to compare with"));
  return parts.join(" · ");
}

/** Needs attention = has uncommitted or unpushed work. Problems are not "attention", they are "unknown". */
export const needsAttention = (h: Hygiene) => !h.problem && ((h.changed ?? 0) > 0 || (h.unpushed ?? 0) > 0);

/** Sort: attention first (most work first), then the rest by path. */
export function sortHygiene(list: Hygiene[]): Hygiene[] {
  const work = (h: Hygiene) => (h.changed ?? 0) + (h.unpushed ?? 0);
  return [...list].sort((a, b) =>
    Number(needsAttention(b)) - Number(needsAttention(a)) || work(b) - work(a) || a.path.localeCompare(b.path));
}

/** The query as sent: trimmed and cut, so a pasted novel is never sent over the bridge. */
export const cleanQuery = (q: string) => q.trim().slice(0, 200);

/** Search is only worth running for 2+ characters; one letter matches half the disk. */
export const searchable = (q: string) => cleanQuery(q).length >= 2;

/** Move a highlighted row with the arrow keys, wrapping, and never out of range for an empty list. */
export function moveIndex(i: number, delta: number, len: number): number {
  if (len <= 0) return 0;
  return (((i + delta) % len) + len) % len;
}

/** Flatten search results into one keyboard-navigable list: projects first, then files. */
export type Row = { kind: "project"; path: string; label: string } | { kind: "file"; path: string; label: string; size: number };
export function searchRows(r: SearchResult, nameOf: (p: string) => string): Row[] {
  return [
    ...r.projects.map((p) => ({ kind: "project" as const, path: p.path, label: p.name })),
    ...r.files.map((f) => ({ kind: "file" as const, path: f.path, label: nameOf(f.path), size: f.size })),
  ];
}
