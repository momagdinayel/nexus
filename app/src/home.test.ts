import { describe, expect, it } from "vitest";
import { sanitizeHome, archiveLine, humanBytes, plural, recentProjects, rulesLine, type HomeSummary } from "./home";
import type { ProjectCard } from "./hub";

const H = (o: Partial<HomeSummary> = {}): HomeSummary => ({
  archive: { batches: 0, files_in_archive: 0, bytes_in_archive: 0, last_batch_at: null, last_label: null },
  archive_dir: "/a", pending_files: 0, pending_bytes: 0, watching: 0, problems: [], ...o,
});
const NOW = 1_000_000_000, D = 86400;

describe("rulesLine", () => {
  it("covers every state", () => {
    expect(rulesLine(H())).toEqual({ text: "No auto-organize rules are switched on.", action: true });
    expect(rulesLine(H({ watching: 2 }))).toEqual({ text: "Nothing is waiting. 2 folders watched.", action: false });
    expect(rulesLine(H({ watching: 1 })).text).toBe("Nothing is waiting. 1 folder watched.");
    expect(rulesLine(H({ watching: 1, pending_files: 1, pending_bytes: 2048 })).text).toBe("1 file (2.0 KB) waiting to be organized.");
    expect(rulesLine(H({ watching: 1, pending_files: 3000, pending_bytes: 5 })).text).toContain("3,000 files");
    // a problem wins over everything, even a stale pending count
    expect(rulesLine(H({ problems: ["bad"], pending_files: 4, watching: 1 })).text).toContain("problem");
  });
});

describe("archiveLine", () => {
  it("is honest about empty, restored and used", () => {
    expect(archiveLine(H(), NOW)).toBe("Nothing archived yet.");
    const restored = H({ archive: { batches: 2, files_in_archive: 0, bytes_in_archive: 0, last_batch_at: NOW - 3 * D, last_label: null } });
    expect(archiveLine(restored, NOW)).toBe("Everything archived has been restored. Last move 3 days ago.");
    const used = H({ archive: { batches: 1, files_in_archive: 1, bytes_in_archive: 1536, last_batch_at: NOW - 100, last_label: "Rules: PDFs" } });
    expect(archiveLine(used, NOW)).toBe("1 file (1.5 KB) in the archive. Last move today: Rules: PDFs.");
    const noDate = H({ archive: { batches: 1, files_in_archive: 2, bytes_in_archive: 0, last_batch_at: null, last_label: null } });
    expect(archiveLine(noDate, NOW)).toBe("2 files (0 B) in the archive.");
  });
});

describe("helpers", () => {
  it("humanBytes and plural", () => {
    expect(humanBytes(0)).toBe("0 B");
    expect(humanBytes(1023)).toBe("1023 B");
    expect(humanBytes(1024 ** 3 * 5)).toBe("5.0 GB");
    expect(humanBytes(Number.MAX_SAFE_INTEGER)).toMatch(/PB$/);
    expect(plural(1, "file")).toBe("1 file");
    expect(plural(0, "file")).toBe("0 files");
  });
  it("recentProjects caps and tolerates nonsense counts", () => {
    const mk = (n: string, m: number | null): ProjectCard => ({ name: n, path: "/" + n, stack: [], has_git: false, branch: null, detached: false, remote: null, last_modified: m });
    const l = [mk("a", 1), mk("b", 3), mk("c", null), mk("d", 2)];
    expect(recentProjects(l, 2).map((p) => p.name)).toEqual(["b", "d"]);
    expect(recentProjects(l, 0)).toEqual([]);
    expect(recentProjects(l, -3)).toEqual([]);
    expect(recentProjects([], 5)).toEqual([]);
  });
});

describe("sanitizeHome", () => {
  it("passes a good summary through unchanged", () => {
    const good = H({ archive: { batches: 2, files_in_archive: 3, bytes_in_archive: 4, last_batch_at: 5, last_label: "x" }, pending_files: 6, problems: ["p"] });
    expect(sanitizeHome(good)).toEqual(good);
  });
  it("turns anything odd into a safe summary, or null when it is not an object", () => {
    for (const bad of [null, undefined, 0, "x", [], true]) expect(sanitizeHome(bad)).toBeNull();
    const s = sanitizeHome({ archive: "no", pending_files: "7", watching: NaN, problems: "oops", archive_dir: 5 })!;
    expect(s.archive).toEqual({ batches: 0, files_in_archive: 0, bytes_in_archive: 0, last_batch_at: null, last_label: null });
    expect([s.pending_files, s.watching, s.archive_dir]).toEqual([0, 0, ""]);
    expect(s.problems).toEqual([]);
    expect(sanitizeHome({ problems: ["a", 1, null, "b"] })!.problems).toEqual(["a", "b"]);
    // the screen's own helpers must never throw on a sanitized summary
    expect(() => { rulesLine(s); archiveLine(s, 1); }).not.toThrow();
    expect(() => { rulesLine(sanitizeHome({})!); archiveLine(sanitizeHome({})!, 1); }).not.toThrow();
  });
});

import { cleanSummary, isMainTab, MAIN_TABS } from "./home";
describe("cleanSummary", () => {
  const g = (paths: string[], wasted: number, noise = false) => ({ paths, wasted_bytes: wasted, noise });
  it("adds duplicate waste and old files, never counting a file twice", () => {
    const s = cleanSummary([g(["/a", "/b"], 100), g(["/c", "/d"], 50, true)], { files: [{ path: "/a", size: 999 }, { path: "/z", size: 40 }] });
    expect(s.rows).toEqual([{ id: "dupes", bytes: 100, count: 1 }, { id: "old", bytes: 40, count: 1 }]);
    expect(s.total).toBe(140);
  });
  it("says nothing when there is nothing, and survives bad numbers", () => {
    expect(cleanSummary([], null)).toEqual({ rows: [], total: 0 });
    expect(cleanSummary([g(["/a"], NaN)], { files: [{ path: "/x", size: -5 }, { path: "/y", size: Infinity }] }).rows).toEqual([]);
  });
  it("keeps five main tabs", () => {
    expect(MAIN_TABS.length).toBe(5);
    expect(isMainTab("home") && isMainTab("history") && !isMainTab("rules") && !isMainTab("hygiene")).toBe(true);
  });
});
