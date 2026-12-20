import { humanBytes } from "./home";
import { N_, t, tp } from "./i18n";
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
export interface Settings { secret_scan_enabled: boolean; weekly_summary_enabled: boolean; last_summary_week: number | null; update_channel: "stable" | "beta" }

export const RISK_LABEL: Record<Risk, string> = {
  at_risk: N_("Only on this computer"),
  unknown: N_("Could not check"),
  watch: N_("Worth a look"),
  ok: N_("Has another copy"),
};

/** Counts per verdict, for the headline. Always has every key. */
export function riskCounts(items: BackupItem[]): Record<Risk, number> {
  const c: Record<Risk, number> = { at_risk: 0, unknown: 0, watch: 0, ok: 0 };
  for (const i of items) c[i.risk] += 1;
  return c;
}

export function backupHeadline(items: BackupItem[]): string {
  if (items.length === 0) return t("No projects in the last scan.");
  const c = riskCounts(items);
  if (c.at_risk === 0 && c.unknown === 0 && c.watch === 0) return t("Every project has another copy and nothing waiting to be saved.");
  const parts: string[] = [];
  if (c.at_risk > 0) parts.push(tp("{n} project may exist only on this computer|{n} projects may exist only on this computer", c.at_risk));
  if (c.watch > 0) parts.push(t("{n} worth a look", { n: c.watch }));
  if (c.unknown > 0) parts.push(t("{n} could not be checked", { n: c.unknown }));
  return parts.join(t(", ")) + ".";
}

/** Pictures in a group that archiving would free, if all but the first (biggest) were archived. */
export function imageGroupSavings(g: ImageGroup): number {
  return g.members.slice(1).reduce((s, m) => s + m.size, 0);
}

export function imageHeadline(r: ImageReport): string {
  if (r.groups.length === 0) {
    const looked = t("No look-alike pictures among {pictures}", { pictures: tp("{n} picture|{n} pictures", r.images_checked) });
    // Never say "none found" about pictures that were not looked at.
    return r.images_unsupported > 0 ? t("{looked} that NEXUS can open.", { looked }) + " " + tp("{n} photo in HEIC or camera RAW formats was not checked.|{n} photos in HEIC or camera RAW formats were not checked.", r.images_unsupported) : `${looked}.`;
  }
  const total = r.groups.reduce((s, g) => s + imageGroupSavings(g), 0);
  return t("{groups} of look-alike pictures; the extra copies take {size}.", { groups: tp("{n} group|{n} groups", r.groups.length), size: humanBytes(total) });
}

/** "1920 × 1080" with a real multiplication sign. */
export const dims = (m: { width: number; height: number }) => `${m.width} × ${m.height}`;

/** Group label: how sure we are. Never claims more than the hash can say. */
export function imageGroupLabel(g: ImageGroup): string {
  return g.looks_identical ? t("Look identical") : t("Look alike (not exactly the same)");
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
  if (r.findings.length === 0) return t("No likely secrets in {files}. This is a hint, not a guarantee.", { files: tp("{n} file|{n} files", r.files_checked) });
  const files = new Set(r.findings.map((f) => f.path)).size;
  return t("{secrets} in {files}{more}. Values are never shown.", { secrets: tp("{n} possible secret|{n} possible secrets", r.findings.length), files: tp("{n} file|{n} files", files), more: r.truncated ? " " + t("(more exist than are shown)") : "" });
}

export const SCHEDULE_LABEL: Record<Schedule, string> = { off: N_("Manual only"), daily: N_("Re-scan every day"), weekly: N_("Re-scan every week") };

export function profileLine(p: ProfileView, now: number): string {
  const n = p.folders.length;
  const base = `${tp("{n} folder|{n} folders", n)}`;
  const last = p.last_scanned == null ? t("never scanned") : t("scanned {when}", { when: agoLabel(p.last_scanned, now) });
  const miss = p.missing.length > 0 ? " · " + tp("{n} folder not found|{n} folders not found", p.missing.length) : "";
  return `${base} · ${last}${miss}`;
}

/** A profile name as typed: trimmed and cut, so the box and the saved name agree. */
export const cleanProfileName = (s: string) => s.replace(/[\u0000-\u001f\u007f]/g, "").trim().slice(0, 40).trim();

/** Can this profile be saved from what is in the form? Returns the reason it cannot. */
export function profileProblem(name: string, folders: string[]): string | null {
  if (cleanProfileName(name) === "") return t("Give the profile a name.");
  if (folders.length === 0) return t("Add at least one folder first.");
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

/** Rules as the screen needs them: a list of rules and an optional message. Anything else is "no rules". */
export function asRulesState<T>(v: unknown): { rules: T[]; error: string | null } {
  if (v === null || typeof v !== "object" || Array.isArray(v)) return { rules: [], error: null };
  const o = v as { rules?: unknown; error?: unknown };
  return { rules: Array.isArray(o.rules) ? (o.rules as T[]) : [], error: typeof o.error === "string" ? o.error : null };
}

/** A reply that should be a list, or an empty list. A backend that answers `null` or something odd
 *  must never be able to blank the whole window. */
export function asList<T>(v: unknown): T[] {
  // `null` and `undefined` entries are dropped too: a list of nothing-values crashes every `.map`.
  return Array.isArray(v) ? (v.filter((x) => x !== null && x !== undefined) as T[]) : [];
}

/** A count from a reply that should be `{ <key>: number }`; `null` when it is not. */
export function countFrom(v: unknown, key: string): number | null {
  if (v === null || typeof v !== "object") return null;
  const n = (v as Record<string, unknown>)[key];
  return typeof n === "number" && Number.isFinite(n) && n >= 0 ? n : null;
}

/** Only the entries that are text; for lists of folder paths. */
export function asStrings(v: unknown): string[] {
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string" && x.length > 0) : [];
}

/**
 * A scan result the screen can rely on. The backend is ours, but a screen that assumes it is right
 * turns one bad reply into a blank window. Required lists are made lists; if the answer is not even
 * an object, this throws a message a person can read.
 */
export function sanitizeScan<T extends object>(v: unknown): T {
  if (v === null || typeof v !== "object" || Array.isArray(v)) throw new Error("The scan returned an answer NEXUS could not read. Nothing was changed.");
  const o = { ...(v as Record<string, unknown>) };
  for (const k of ["skipped", "roots", "similar", "projects", "repeated_projects", "secret_name_warnings", "duplicate_folders", "biggest_folders"]) {
    o[k] = asList(o[k]);
  }
  const d = (o.duplicates && typeof o.duplicates === "object" ? o.duplicates : {}) as Record<string, unknown>;
  o.duplicates = { files_considered: 0, partial_hashed: 0, full_hashed: 0, unreadable: [], ...d, groups: asList(d.groups) };
  const c = (o.changes && typeof o.changes === "object" ? o.changes : {}) as Record<string, unknown>;
  o.changes = { since: null, gone_large: 0, files_delta: 0, bytes_delta: 0, wasted_delta: 0, ...c, new_large: asList(c.new_large), grown: asList(c.grown) };
  o.disk = o.disk && typeof o.disk === "object" ? o.disk : { total: 0, free: 0, level: "unknown" };
  for (const k of ["files_scanned", "walk_ms", "hash_ms"]) if (typeof o[k] !== "number") o[k] = 0;
  return o as T;
}

/** A reply that should be an object with the given list fields; missing or wrong ones become []. */
export function withLists<T extends object>(v: unknown, keys: (keyof T)[], numbers: (keyof T)[] = []): T | null {
  if (v === null || typeof v !== "object" || Array.isArray(v)) return null;
  const o = { ...(v as Record<string, unknown>) };
  for (const k of keys) o[k as string] = asList(o[k as string]);
  for (const k of numbers) if (typeof o[k as string] !== "number" || !Number.isFinite(o[k as string])) o[k as string] = 0;
  return o as T;
}

/**
 * What to tell the user after a restore that did not restore everything. The backend gives one
 * reason per file; saying "a file already exists there" for all of them was wrong when the
 * archived copy had been removed or changed. Says the real causes, in plain words.
 */
export function undoFailureNote(failed: { reason: string }[]): string {
  if (failed.length === 0) return "";
  const n = failed.length;
  const has = (re: RegExp) => failed.some((f) => re.test(f.reason));
  const causes: string[] = [];
  if (has(/already exists/i)) causes.push(t("a file is already in the original place"));
  if (has(/missing/i)) causes.push(t("the archived copy is missing (removed outside NEXUS)"));
  if (has(/size NEXUS recorded|not a plain file/i)) causes.push(t("the archived file was changed, so it was left alone"));
  if (causes.length === 0) causes.push(t("see the reason shown for the file"));
  const first = causes.join("; ").replace(/^./, (c) => c.toUpperCase());
  const keep = has(/missing/i) && failed.every((f) => /missing/i.test(f.reason)) ? "" : " " + t("They stay where they are.");
  return `${tp("{n} could not be restored.|{n} could not be restored.", n)} ${first}.${keep}`;
}
