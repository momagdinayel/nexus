// Helpers for the Tidy-up and Disk map screens. Every reply is normalised first (the interface
// never trusts the shape of what it is given) and every sentence is built here, where it is tested.
import { t, tp } from "./i18n";

export type TidyKind = "empty_folder" | "zero_byte_file" | "broken_link";
export interface TidyItem { path: string; kind: TidyKind; note: string; modified: number | null; target: string | null }
export interface TidyReport {
  items: TidyItem[]; empty_folders: number; zero_byte_files: number; broken_links: number; unreadable_folders: string[]; truncated: boolean;
}
export interface MapEntry { name: string; path: string; bytes: number; files: number; is_folder: boolean }
export interface Box { x: number; y: number; w: number; h: number }
export interface DiskMapView {
  folder: string; total_bytes: number; total_files: number; entries: MapEntry[]; other_bytes: number; other_count: number; boxes: Box[]; roots: string[];
}

const isObj = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === "object" && !Array.isArray(v);
const str = (v: unknown, d = ""): string => (typeof v === "string" ? v : d);
const num = (v: unknown, d = 0): number => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : d);
const strings = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string" && x.length > 0) : []);

const KINDS: TidyKind[] = ["empty_folder", "zero_byte_file", "broken_link"];

export function asTidy(v: unknown): TidyReport | null {
  if (!isObj(v)) return null;
  const items: TidyItem[] = [];
  if (Array.isArray(v.items)) {
    for (const x of v.items) {
      if (!isObj(x) || typeof x.path !== "string" || !x.path || typeof x.kind !== "string" || !KINDS.includes(x.kind as TidyKind)) continue;
      items.push({ path: x.path, kind: x.kind as TidyKind, note: str(x.note), modified: typeof x.modified === "number" && Number.isFinite(x.modified) ? x.modified : null, target: typeof x.target === "string" ? x.target : null });
    }
  }
  // The counts come from the items we kept, unless the reply says more were cut off.
  const count = (k: TidyKind, claimed: unknown) => Math.max(items.filter((i) => i.kind === k).length, num(claimed));
  return {
    items, empty_folders: count("empty_folder", v.empty_folders), zero_byte_files: count("zero_byte_file", v.zero_byte_files), broken_links: count("broken_link", v.broken_links),
    unreadable_folders: strings(v.unreadable_folders), truncated: v.truncated === true,
  };
}

export function tidyHeadline(r: TidyReport): string {
  if (r.items.length === 0) return t("Nothing to tidy: no empty folders, empty files or broken links were found.");
  const parts: string[] = [];
  if (r.empty_folders) parts.push(tp("{n} empty folder|{n} empty folders", r.empty_folders));
  if (r.zero_byte_files) parts.push(tp("{n} empty file|{n} empty files", r.zero_byte_files));
  if (r.broken_links) parts.push(tp("{n} broken link|{n} broken links", r.broken_links));
  let s = t("Found {list}.", { list: parts.join(t(", ")) });
  if (r.truncated) s += " " + t("(More exist than are listed.)");
  if (r.unreadable_folders.length) s += " " + tp("{n} folder could not be read, so the list may be incomplete.|{n} folders could not be read, so the list may be incomplete.", r.unreadable_folders.length);
  return s;
}

export const tidyKindLabel = (k: TidyKind): string =>
  k === "empty_folder" ? t("Empty folder") : k === "zero_byte_file" ? t("Empty file") : t("Broken link");

/** The sentence under each item. Built here from the kind (not from the backend's English note), so it can be translated. */
export function tidyNote(i: TidyItem): string {
  if (i.kind === "broken_link") return t("A link whose target no longer exists.");
  if (i.kind === "zero_byte_file") return t("A file with nothing in it.");
  const m = /^Holds nothing but (.+)\.$/.exec(i.note);
  return m ? t("Holds nothing but {names}.", { names: m[1] }) : t("A folder with nothing in it.");
}

const box = (x: unknown): Box => {
  if (!isObj(x)) return { x: 0, y: 0, w: 0, h: 0 };
  const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? Math.min(Math.max(v, 0), 100) : 0);
  return { x: n(x.x), y: n(x.y), w: n(x.w), h: n(x.h) };
};
const entry = (x: unknown): MapEntry | null =>
  isObj(x) && typeof x.path === "string" && x.path ? { name: str(x.name, x.path), path: x.path, bytes: num(x.bytes), files: num(x.files), is_folder: x.is_folder === true } : null;

/** A disk-map reply with one box per entry (a missing box is a zero box: the entry is still listed). */
export function asDiskMap(v: unknown): DiskMapView | null {
  if (!isObj(v) || typeof v.folder !== "string" || !v.folder) return null;
  const rawEntries = Array.isArray(v.entries) ? v.entries : [];
  const rawBoxes = Array.isArray(v.boxes) ? v.boxes : [];
  const entries: MapEntry[] = [];
  const boxes: Box[] = [];
  rawEntries.forEach((x, i) => { const e = entry(x); if (e) { entries.push(e); boxes.push(box(rawBoxes[i])); } });
  return {
    folder: v.folder, total_bytes: num(v.total_bytes), total_files: num(v.total_files), entries, other_bytes: num(v.other_bytes), other_count: num(v.other_count), boxes, roots: strings(v.roots),
  };
}

const norm = (p: string) => p.replace(/\\/g, "/").replace(/\/+$/, "");

/** Where "up one folder" goes: the parent, or null at a scanned folder (it cannot go above what was scanned). */
export function parentWithin(folder: string, roots: string[]): string | null {
  const trail = breadcrumb(folder, roots);
  return trail.length >= 2 ? trail[trail.length - 2].path : null;
}

/** The trail from a scanned folder down to the folder being looked at, each part clickable. A folder
 *  that is in no scanned folder is a trail of one (itself), so there is nothing above it to go to. */
export function breadcrumb(folder: string, roots: string[]): { label: string; path: string }[] {
  const f = norm(folder);
  const root = roots.map(norm).filter((r) => r && (f === r || f.startsWith(r + "/"))).sort((a, b) => b.length - a.length)[0];
  if (root === undefined) return [{ label: folder, path: folder }];
  const sep = folder.includes("\\") && !folder.includes("/") ? "\\" : "/";
  let acc = folder.slice(0, root.length);
  const out = [{ label: root.split("/").pop() || root, path: acc }];
  for (const part of f.slice(root.length).split("/").filter(Boolean)) {
    acc = acc + (acc.endsWith(sep) ? "" : sep) + part;
    out.push({ label: part, path: acc });
  }
  return out;
}

export function mapHeadline(m: DiskMapView, bytesLabel: (n: number) => string): string {
  if (m.entries.length === 0) return t("Nothing in this folder (in the last scan).");
  return t("{size} in {files}.", { size: bytesLabel(m.total_bytes), files: tp("{n} file|{n} files", m.total_files) });
}

export const sharePercent = (bytes: number, total: number): string => (total > 0 ? `${((bytes * 100) / total).toFixed(bytes * 100 / total < 10 ? 1 : 0)}%` : "0%");

/** Colour strength 0..1 for a box: the biggest are the strongest. Never NaN. */
export function boxStrength(bytes: number, biggest: number): number {
  if (!(biggest > 0) || !(bytes > 0)) return 0.1;
  return Math.min(1, Math.max(0.1, Math.sqrt(bytes / biggest)));
}
