// Small pure helpers for: scan history lines, folders dropped onto the window, the remembered tab,
// the keyboard shortcuts list, the "What's new" note, and the wording of an update offer.
import { N_, t, tp } from "./i18n";
import { humanBytes } from "./home";
import { signedBytes } from "./everyday";
import type { UpdateInfo } from "./everyday";

export interface HistoryRow {
  taken_at: number; files: number; bytes: number; wasted: number;
  files_delta: number | null; bytes_delta: number | null; wasted_delta: number | null;
  archived_files: number; archived_bytes: number;
}

const MAX_ROWS = 100;
const count = (n: unknown): number => (typeof n === "number" && Number.isFinite(n) && n >= 0 && n < 1e15 ? n : 0);
const delta = (n: unknown): number | null => (typeof n === "number" && Number.isFinite(n) && Math.abs(n) < 1e15 ? n : null);

/** The history reply, made safe to draw: rows without a real time are dropped; every number is a real number or 0 / null. */
export function cleanHistory(v: unknown): HistoryRow[] {
  if (!Array.isArray(v)) return [];
  const out: HistoryRow[] = [];
  for (const r of v) {
    if (!r || typeof r !== "object") continue;
    const o = r as Record<string, unknown>;
    if (typeof o.taken_at !== "number" || !Number.isFinite(o.taken_at)) continue;
    out.push({
      taken_at: o.taken_at, files: count(o.files), bytes: count(o.bytes), wasted: count(o.wasted),
      files_delta: delta(o.files_delta), bytes_delta: delta(o.bytes_delta), wasted_delta: delta(o.wasted_delta),
      archived_files: count(o.archived_files), archived_bytes: count(o.archived_bytes),
    });
    if (out.length >= MAX_ROWS) break;
  }
  return out;
}

const finite = (n: unknown): n is number => typeof n === "number" && Number.isFinite(n) && Math.abs(n) < 1e15;

/** "3 more files · +2.0 GB · duplicates +1.0 GB". Nothing to compare with = the first scan. */
export function historyLine(r: HistoryRow): string {
  if (!finite(r.files_delta) && !finite(r.bytes_delta) && !finite(r.wasted_delta)) return t("First scan on record.");
  const parts: string[] = [];
  const f = finite(r.files_delta) ? r.files_delta : 0, b = finite(r.bytes_delta) ? r.bytes_delta : 0, w = finite(r.wasted_delta) ? r.wasted_delta : 0;
  if (f > 0) parts.push(tp("{n} more file|{n} more files", f));
  if (f < 0) parts.push(tp("{n} fewer file|{n} fewer files", -f));
  if (b !== 0) parts.push(signedBytes(b));
  if (w !== 0) parts.push(t("duplicates {size}", { size: signedBytes(w) }));
  return parts.length ? parts.join(" · ") : t("No change since the scan before.");
}

export function historyArchivedLine(r: HistoryRow): string {
  if (!finite(r.archived_files) || r.archived_files <= 0) return "";
  return t("{files} archived since then ({size}).", { files: tp("{n} file|{n} files", r.archived_files), size: humanBytes(finite(r.archived_bytes) ? r.archived_bytes : 0) });
}

const same = (a: string, b: string) => {
  const win = /^[A-Za-z]:[\\/]/.test(a) || /^[A-Za-z]:[\\/]/.test(b);
  const n = (p: string) => (win ? p.replace(/\//g, "\\").toLowerCase() : p).replace(/[\\/]+$/, "");
  return n(a) === n(b);
};

/** Add dropped folders to the list: each once (Windows spelling-insensitive), in order, never past `limit`. */
export function mergeDropped(current: string[], dropped: unknown, limit: number): { folders: string[]; added: number; full: boolean } {
  const folders = [...current];
  let added = 0, full = false;
  for (const d of Array.isArray(dropped) ? dropped : []) {
    if (typeof d !== "string" || !d) continue;
    if (folders.some((f) => same(f, d))) continue;
    if (folders.length >= limit) { full = true; continue; }
    folders.push(d); added++;
  }
  return { folders, added, full };
}

/** The saved tab if it is one we know and can show now, else Home. */
export function tabFromSaved<T extends string>(saved: unknown, allowed: ReadonlySet<T>): T | "home" {
  return typeof saved === "string" && allowed.has(saved as T) ? (saved as T) : "home"; // a Set holds only what we put in it, so "__proto__" is not there
}

export interface Shortcut { keys: string[]; what: string }
/** `Mod` is Cmd on a Mac and Ctrl elsewhere. The wording is translated where it is shown. */
export const SHORTCUTS: Shortcut[] = [
  { keys: ["Mod", "K"], what: N_("Quick search: find a file or project from your last scan") },
  { keys: ["?"], what: N_("Show this list of shortcuts") },
  { keys: ["Esc"], what: N_("Close a window such as this list, a preview or the search") },
  { keys: ["Tab"], what: N_("Move to the next button or field") },
  { keys: ["Enter"], what: N_("Press the button that has the focus") },
];

/** Changes of this version, shown once after an update. */
export const WHATS_NEW: string[] = [
  N_("Drag a folder onto the window to add it to the scan list."),
  N_("Save a report: duplicates, large files or the biggest folders as a spreadsheet file, or a short summary."),
  N_("Scan history: see how each scan compares with the one before, and what you archived in between."),
  N_("NEXUS reopens with the same window size and place, and on the tab you were using."),
  N_("Press ? to see the keyboard shortcuts."),
  N_("You choose which updates to be offered: stable releases only, or test versions (betas) too. Nothing installs unless you press Install update."),
];
export const whatsNewItems = (): string[] => WHATS_NEW.map((s) => t(s));

/** What the footer says about the result of "Check for updates". A beta is called a test version and the user is told it is their choice. */
export function updateOfferText(u: UpdateInfo & { is_beta?: boolean; no_stable?: boolean }): string {
  if (u.newer && u.latest) {
    const base = t("A newer version is available: {latest}. You have {current}.", { latest: u.latest, current: u.current });
    return u.is_beta ? base + " " + t("This is a beta, a test version. Installing it is up to you; you can keep using your current version.") : base;
  }
  if (u.latest) return t("You have the latest version ({current}).", { current: u.current });
  if (u.no_stable) return t("No stable release is available yet. You have {current}. Switch to “include betas” to see test versions.", { current: u.current });
  return t("Could not read the latest version. Try again later, or open the releases page.");
}

export const channelHelp = (c: "stable" | "beta"): string =>
  c === "stable" ? t("Offer final releases only. Betas are skipped.") : t("Also offer test versions (betas). They may have rough edges.");
