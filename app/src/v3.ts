import { humanBytes, plural } from "./home";
import { agoLabel } from "./hub";

export type Risk = "at_risk" | "unknown" | "watch" | "ok";
export interface BackupItem { path: string; name: string; risk: Risk; reasons: string[] }
export interface Finding { path: string; line: number; kind: string }
export interface LeakReport { findings: Finding[]; files_checked: number; files_skipped: number; truncated: boolean }
export interface ImageMember { path: string; size: number; width: number; height: number; mtime: number }
export interface ImageGroup { members: ImageMember[]; looks_identical: boolean; max_distance: number }
export interface ImageReport { groups: ImageGroup[]; images_checked: number; images_unreadable: number; images_unsupported: number; images_flat: number; truncated: boolean }
export type Schedule = "off" | "daily" | "weekly";
export interface ProfileView { name: string; folders: string[]; schedule: Schedule; last_scanned: number | null; missing: string[] }
export interface Settings { secret_scan_enabled: boolean; weekly_summary_enabled: boolean; last_summary_week: number | null }

export const RISK_LABEL: Record<Risk, string> = {
  at_risk: "Only on this computer",
  unknown: "Could not check",
  watch: "Worth a look",
  ok: "Has another copy",
};

/** Counts per verdict, for the headline. Always has every key. */
export function riskCounts(items: BackupItem[]): Record<Risk, number> {
  const c: Record<Risk, number> = { at_risk: 0, unknown: 0, watch: 0, ok: 0 };
  for (const i of items) c[i.risk] += 1;
  return c;
}

export function backupHeadline(items: BackupItem[]): string {
  if (items.length === 0) return "No projects in the last scan.";
  const c = riskCounts(items);
  if (c.at_risk === 0 && c.unknown === 0 && c.watch === 0) return "Every project has another copy and nothing waiting to be saved.";
  const parts: string[] = [];
  if (c.at_risk > 0) parts.push(`${plural(c.at_risk, "project")} may exist only on this computer`);
  if (c.watch > 0) parts.push(`${c.watch} worth a look`);
  if (c.unknown > 0) parts.push(`${c.unknown} could not be checked`);
  return parts.join(", ") + ".";
}

/** Pictures in a group that archiving would free, if all but the first (biggest) were archived. */
export function imageGroupSavings(g: ImageGroup): number {
  return g.members.slice(1).reduce((s, m) => s + m.size, 0);
}

export function imageHeadline(r: ImageReport): string {
  if (r.groups.length === 0) {
    const looked = `No look-alike pictures among ${plural(r.images_checked, "picture")}`;
    // Never say "none found" about pictures that were not looked at.
    return r.images_unsupported > 0 ? `${looked} that NEXUS can open. ${plural(r.images_unsupported, "photo")} in HEIC or camera RAW formats were not checked.` : `${looked}.`;
  }
  const total = r.groups.reduce((s, g) => s + imageGroupSavings(g), 0);
  return `${plural(r.groups.length, "group")} of look-alike pictures; the extra copies take ${humanBytes(total)}.`;
}

/** "1920 × 1080" with a real multiplication sign. */
export const dims = (m: { width: number; height: number }) => `${m.width} × ${m.height}`;

/** Group label: how sure we are. Never claims more than the hash can say. */
export function imageGroupLabel(g: ImageGroup): string {
  return g.looks_identical ? "Look identical" : "Look alike (not exactly the same)";
}

/** Findings grouped by file, for display; stable order, empty-safe. */
export function groupFindings(findings: Finding[]): { path: string; items: Finding[] }[] {
  const by = new Map<string, Finding[]>();
  for (const f of findings) {
    const l = by.get(f.path);
    if (l) l.push(f); else by.set(f.path, [f]);
  }
  return [...by.entries()]
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([path, items]) => ({ path, items: [...items].sort((a, b) => a.line - b.line) }));
}

export function leakHeadline(r: LeakReport): string {
  if (r.findings.length === 0) return `No likely secrets in ${plural(r.files_checked, "file")}. This is a hint, not a guarantee.`;
  const files = new Set(r.findings.map((f) => f.path)).size;
  return `${plural(r.findings.length, "possible secret")} in ${plural(files, "file")}${r.truncated ? " (more exist than are shown)" : ""}. Values are never shown.`;
}

export const SCHEDULE_LABEL: Record<Schedule, string> = { off: "Manual only", daily: "Re-scan every day", weekly: "Re-scan every week" };

export function profileLine(p: ProfileView, now: number): string {
  const n = p.folders.length;
  const base = `${plural(n, "folder")}`;
  const last = p.last_scanned == null ? "never scanned" : `scanned ${agoLabel(p.last_scanned, now)}`;
  const miss = p.missing.length > 0 ? ` · ${plural(p.missing.length, "folder")} not found` : "";
  return `${base} · ${last}${miss}`;
}

/** A profile name as typed: trimmed and cut, so the box and the saved name agree. */
export const cleanProfileName = (s: string) => s.replace(/[\u0000-\u001f\u007f]/g, "").trim().slice(0, 40).trim();

/** Can this profile be saved from what is in the form? Returns the reason it cannot. */
export function profileProblem(name: string, folders: string[]): string | null {
  if (cleanProfileName(name) === "") return "Give the profile a name.";
  if (folders.length === 0) return "Add at least one folder first.";
  return null;
}

/**
 * How many selected files are NOT on screen. A file is on screen if any list the user is looking
 * at shows it; selections survive switching tabs and filtering, so this must know about every
 * list that can hold a checkbox. `shown` is the union of those lists.
 */
export function countHidden(selected: Iterable<string>, shown: Set<string>): number {
  let n = 0;
  for (const p of selected) if (!shown.has(p)) n++;
  return n;
}
