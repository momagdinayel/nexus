// Pure helpers for: big old files, the archive check, protected folders, loading a settings file,
// the text-size choice, and the tag on a group of similar names. No React, so they can be tested alone.
import { N_, t, tp } from "./i18n";
import { humanBytes } from "./home";

const num = (n: unknown, max = 1e15): number => (typeof n === "number" && Number.isFinite(n) && n >= 0 && n < max ? n : 0);
const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});

export const MAX_DRAWN = 500;

export interface OldFile { path: string; size: number; mtime: number; age_days: number }
export interface OldReport { files: OldFile[]; total: number; total_bytes: number; unknown_age: number }

export function cleanOldReport(v: unknown): OldReport {
  const o = obj(v);
  const files: OldFile[] = [];
  for (const r of Array.isArray(o.files) ? o.files : []) {
    const x = obj(r);
    if (typeof x.path !== "string" || !x.path) continue;
    files.push({ path: x.path, size: num(x.size), mtime: typeof x.mtime === "number" && Number.isFinite(x.mtime) ? x.mtime : 0, age_days: num(x.age_days) });
    if (files.length >= MAX_DRAWN) break;
  }
  return { files, total: num(o.total), total_bytes: num(o.total_bytes), unknown_age: num(o.unknown_age) };
}

export function oldHeadline(r: OldReport): string {
  if (r.total === 0) return t("No big files untouched for that long.");
  return t("{files} untouched for that long, {size} in all.", { files: tp("{n} big file|{n} big files", r.total), size: humanBytes(r.total_bytes) });
}

export function ageLabel(days: number): string {
  const d = num(days);
  if (d >= 365) return tp("{n} year|{n} years", Math.round(d / 365));
  return tp("{n} day|{n} days", Math.round(d));
}

export interface CheckProblem { path: string; batch_id: string; detail: string }
export interface ArchiveCheck {
  files: number; ok: number; missing: CheckProblem[]; changed: CheckProblem[]; unreadable: CheckProblem[];
  newly_fingerprinted: number; rule_batches_skipped: number; fingerprints_reset: number; truncated: boolean;
}
const problems = (v: unknown): CheckProblem[] =>
  (Array.isArray(v) ? v : []).flatMap((r) => {
    const x = obj(r);
    return typeof x.path === "string" && x.path ? [{ path: x.path, batch_id: typeof x.batch_id === "string" ? x.batch_id : "", detail: typeof x.detail === "string" ? x.detail : "" }] : [];
  }).slice(0, 1000);

export function cleanArchiveCheck(v: unknown): ArchiveCheck {
  const o = obj(v);
  return {
    files: num(o.files), ok: num(o.ok), missing: problems(o.missing), changed: problems(o.changed), unreadable: problems(o.unreadable),
    newly_fingerprinted: num(o.newly_fingerprinted), rule_batches_skipped: num(o.rule_batches_skipped), fingerprints_reset: num(o.fingerprints_reset), truncated: o.truncated === true,
  };
}

export function archiveCheckHeadline(r: ArchiveCheck): string {
  const bad = r.missing.length + r.changed.length + r.unreadable.length;
  if (bad > 0) return t("{problems} found among {files}. Nothing was changed or repaired.", { problems: tp("{n} problem|{n} problems", bad), files: tp("{n} archived file|{n} archived files", r.files) });
  if (r.files === 0) return t("The archive holds nothing to check.");
  if (r.files === 1) return t("The 1 archived file is there and unchanged.");
  return t("All {n} archived files are there and unchanged.", { n: r.files });
}

export interface ProtectedView { path: string; exists: boolean }
export function cleanProtected(v: unknown): ProtectedView[] {
  return (Array.isArray(v) ? v : []).flatMap((r) => {
    const x = obj(r);
    return typeof x.path === "string" && x.path ? [{ path: x.path, exists: x.exists === true }] : [];
  }).slice(0, 200);
}
export const cleanProtectedLeftOut = (v: unknown): number => num(v, 1e12);

export interface ImportReport { rules_added: number; rules_skipped: number; pins_added: number; protected_added: number; folders_missing: number; channel_set: boolean }
export function importLine(v: unknown): string {
  const o = obj(v);
  const [ra, rs, pa, pr, fm] = [num(o.rules_added), num(o.rules_skipped), num(o.pins_added), num(o.protected_added), num(o.folders_missing)];
  const bits: string[] = [];
  if (ra) bits.push(t("{rules} added, switched off until you turn them on.", { rules: tp("{n} rule|{n} rules", ra) }));
  if (pa) bits.push(t("{folders} pinned.", { folders: tp("{n} folder|{n} folders", pa) }));
  if (pr) bits.push(t("{folders} protected.", { folders: tp("{n} folder|{n} folders", pr) }));
  if (o.channel_set === true) bits.push(t("Update choice loaded."));
  if (rs) bits.push(tp("{n} rule was skipped (already there or not allowed).|{n} rules were skipped (already there or not allowed).", rs));
  if (fm) bits.push(t("{folders} are not on this computer and were left out.", { folders: tp("{n} folder|{n} folders", fm) }));
  return bits.length ? bits.join(" ") : t("Nothing new was added.");
}

export type TextSize = "normal" | "large" | "larger";
export const SIZE_KEY = "nexus.textsize";
export const SIZE_CHOICES: TextSize[] = ["normal", "large", "larger"];
export const sizeFromSaved = (v: unknown): TextSize => (v === "large" || v === "larger" ? v : "normal");
export const nextSize = (s: TextSize): TextSize => SIZE_CHOICES[(SIZE_CHOICES.indexOf(s) + 1) % SIZE_CHOICES.length];
const SIZE_NAME: Record<TextSize, string> = { normal: N_("normal"), large: N_("large"), larger: N_("larger") };
export const sizeLabel = (s: TextSize): string => t("Text size: {size}", { size: t(SIZE_NAME[s]) });

export const nearNameTag = (kind: string): string =>
  kind === "ArchiveBesideFolder" ? t("archive beside folder") : kind === "NearName" ? t("almost the same name") : t("versions / copies");
