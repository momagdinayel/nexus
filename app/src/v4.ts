// Helpers for the v0.4 screens: verify a copy, "where did my file go?", rebuildable folders.
// Every reply is normalised first (the interface never trusts the shape of what it is given), and
// every sentence is built here, where it is tested.

export interface Difference { path: string; detail: string }
export interface VerifyReport {
  original: string; copy: string;
  files_in_original: number; files_in_copy: number; same: number;
  missing: Difference[]; different: Difference[]; extra: Difference[]; unchecked: Difference[];
  unreadable_folders: string[]; identical: boolean; incomplete: boolean; truncated: boolean;
}
export interface ArchivedHit {
  batch_id: string; original: string; archived: string; size: number; archived_at: number;
  label: string | null; missing: boolean;
}
export type RebuildKind = "node_modules" | "rust_target" | "maven_target" | "python_venv" | "gradle_build" | "gradle_cache" | "js_build_output";
export interface Rebuildable {
  path: string; kind: RebuildKind; project: string; bytes: number; files: number;
  size_is_lower_bound: boolean; project_last_touched: number; days_idle: number; regenerate: string;
}
export interface RebuildableReport {
  items: Rebuildable[]; total_bytes: number; unreadable_folders: string[]; age_unknown: number; truncated: boolean;
}

const isObj = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === "object" && !Array.isArray(v);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const num = (v: unknown, d = 0): number => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : d);
const bool = (v: unknown): boolean => v === true;
const list = <T,>(v: unknown, f: (x: unknown) => T | null): T[] => (Array.isArray(v) ? v.map(f).filter((x): x is T => x !== null) : []);
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);

const diff = (x: unknown): Difference | null => (isObj(x) && typeof x.path === "string" && x.path ? { path: x.path, detail: str(x.detail) } : null);

/** A verify reply in a known shape. A reply that is not an object is NOT turned into "identical". */
export function asVerify(v: unknown): VerifyReport | null {
  if (!isObj(v)) return null;
  const missing = list(v.missing, diff), different = list(v.different, diff), extra = list(v.extra, diff), unchecked = list(v.unchecked, diff);
  const unreadable_folders = strings(v.unreadable_folders);
  const incomplete = bool(v.incomplete) || unchecked.length > 0 || unreadable_folders.length > 0;
  // "identical" is recomputed here: a reply that claims it while listing differences is not believed.
  const identical = bool(v.identical) && !incomplete && missing.length + different.length + extra.length === 0;
  return {
    original: str(v.original), copy: str(v.copy), files_in_original: num(v.files_in_original), files_in_copy: num(v.files_in_copy),
    same: num(v.same), missing, different, extra, unchecked, unreadable_folders, identical, incomplete, truncated: bool(v.truncated),
  };
}

export function verifyHeadline(r: VerifyReport): string {
  if (r.identical) return `The copy matches: all ${r.same.toLocaleString()} ${r.same === 1 ? "file is" : "files are"} identical, nothing is missing and nothing extra.`;
  const parts: string[] = [];
  if (r.missing.length) parts.push(`${r.missing.length.toLocaleString()}${r.truncated ? "+" : ""} missing from the copy`);
  if (r.different.length) parts.push(`${r.different.length.toLocaleString()} different`);
  if (r.extra.length) parts.push(`${r.extra.length.toLocaleString()} only in the copy`);
  if (r.unchecked.length) parts.push(`${r.unchecked.length.toLocaleString()} could not be checked`);
  let s = parts.length ? `The copy does not match: ${parts.join(", ")}.` : "No differences were found.";
  if (r.unreadable_folders.length) s += ` ${r.unreadable_folders.length} folder${r.unreadable_folders.length === 1 ? "" : "s"} could not be read, so this answer may be incomplete.`;
  return s;
}

/** The lists in the order a person wants to read them: what is wrong with the copy first. */
export function verifySections(r: VerifyReport): { id: string; title: string; items: Difference[] }[] {
  return [
    { id: "missing", title: "Missing from the copy", items: r.missing },
    { id: "different", title: "Different content", items: r.different },
    { id: "unchecked", title: "Could not be checked", items: r.unchecked },
    { id: "extra", title: "Only in the copy", items: r.extra },
  ].filter((s) => s.items.length > 0);
}

const hit = (x: unknown): ArchivedHit | null => {
  if (!isObj(x) || typeof x.batch_id !== "string" || !x.batch_id || typeof x.original !== "string" || !x.original) return null;
  return { batch_id: x.batch_id, original: x.original, archived: str(x.archived), size: num(x.size), archived_at: num(x.archived_at), label: typeof x.label === "string" ? x.label : null, missing: bool(x.missing) };
};
export const asArchivedHits = (v: unknown): ArchivedHit[] => list(v, hit);

export function findHeadline(query: string, hits: ArchivedHit[]): string {
  const q = query.trim();
  if (!q) return "";
  if (hits.length === 0) return `Nothing archived matches “${q.slice(0, 80)}”.`;
  const gone = hits.filter((h) => h.missing).length;
  const base = `${hits.length}${hits.length >= 200 ? "+" : ""} archived ${hits.length === 1 ? "file matches" : "files match"}.`;
  return gone ? `${base} ${gone} ${gone === 1 ? "has" : "have"} no archived copy any more (removed outside NEXUS).` : base;
}

const KINDS: Record<RebuildKind, string> = {
  node_modules: "Node packages", rust_target: "Rust build", maven_target: "Maven build", python_venv: "Python environment",
  gradle_build: "Gradle build", gradle_cache: "Gradle cache", js_build_output: "Web build output",
};
// Own keys only: `"constructor" in KINDS` is true through the prototype chain.
export const kindLabel = (k: string): string => (Object.prototype.hasOwnProperty.call(KINDS, k) ? KINDS[k as RebuildKind] : "Build folder");

const item = (x: unknown): Rebuildable | null => {
  if (!isObj(x) || typeof x.path !== "string" || !x.path) return null;
  return {
    path: x.path, kind: (typeof x.kind === "string" ? x.kind : "node_modules") as RebuildKind, project: str(x.project), bytes: num(x.bytes), files: num(x.files),
    size_is_lower_bound: bool(x.size_is_lower_bound), project_last_touched: num(x.project_last_touched), days_idle: num(x.days_idle), regenerate: str(x.regenerate),
  };
};
export function asRebuildable(v: unknown): RebuildableReport | null {
  if (!isObj(v)) return null;
  const items = list(v.items, item);
  return { items, total_bytes: items.reduce((s, i) => s + i.bytes, 0), unreadable_folders: strings(v.unreadable_folders), age_unknown: num(v.age_unknown), truncated: bool(v.truncated) };
}

export function idleLabel(days: number): string {
  if (days < 1) return "touched today";
  if (days < 60) return `idle ${days} day${days === 1 ? "" : "s"}`;
  if (days < 730) return `idle ${Math.round(days / 30)} months`;
  return `idle ${Math.round(days / 365)} years`;
}

export function rebuildableHeadline(r: RebuildableReport, bytesLabel: (n: number) => string): string {
  if (r.items.length === 0) return "No rebuildable folders of that size in projects idle that long.";
  return `${r.items.length}${r.truncated ? "+" : ""} folder${r.items.length === 1 ? "" : "s"}, ${bytesLabel(r.total_bytes)} that could be made again. NEXUS only lists them; it never deletes anything.`;
}

/** Bounds for the two filters: whole numbers, never negative, never absurd. */
export function clampDays(v: string | number): number {
  const n = Math.floor(Number(v));
  return Number.isFinite(n) ? Math.min(Math.max(n, 0), 36_500) : 90;
}
export function clampMb(v: string | number): number {
  const n = Math.floor(Number(v));
  return Number.isFinite(n) ? Math.min(Math.max(n, 0), 1_000_000) : 50;
}
