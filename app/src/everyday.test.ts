import { describe, expect, it } from "vitest";
import { changeLines, cleanQuery, diskLine, hygieneText, moveIndex, needsAttention, searchable, searchRows, signedBytes, sortHygiene, type ChangeReport, type Hygiene } from "./everyday";

const G = 1024 ** 3, D = 86400, NOW = 1_000_000_000;

describe("diskLine", () => {
  it("says what is true for every level, including unknown", () => {
    expect(diskLine({ total: 500 * G, free: 250 * G, level: "ok" })).toEqual({ text: "250.0 GB free of 500.0 GB (50%).", level: "ok" });
    expect(diskLine({ total: 500 * G, free: 30 * G, level: "low" }).text).toContain("getting full");
    expect(diskLine({ total: 500 * G, free: 1 * G, level: "critical" }).text).toContain("almost full");
    expect(diskLine({ total: 0, free: 0, level: "unknown" })).toEqual({ text: "Free disk space could not be read.", level: "unknown" });
    expect(diskLine({ total: 0, free: 0, level: "ok" }).level).toBe("unknown"); // a zero total is never "fine"
  });
});

describe("changeLines", () => {
  const base: ChangeReport = { since: NOW - 3 * D, new_large: [], gone_large: 0, grown: [], files_delta: 0, bytes_delta: 0, wasted_delta: 0 };
  it("is empty without an earlier scan, quiet when nothing changed, specific otherwise", () => {
    expect(changeLines({ ...base, since: null }, NOW)).toEqual([]);
    expect(changeLines(base, NOW)).toEqual(["Nothing big changed since the last scan (3 days ago)."]);
    const l = changeLines({ ...base, new_large: [["/a", 1]], grown: [{ path: "/f", from: 0, to: 1 }], wasted_delta: 2 * G }, NOW);
    expect(l).toEqual(["1 new large file since the last scan (3 days ago).", "1 folder grew by 100 MB or more.", "Duplicate copies now take +2.0 GB more."]);
    expect(changeLines({ ...base, wasted_delta: -5 * G }, NOW)[0]).toBe("Duplicate copies take −5.0 GB less than before.");
  });
  it("signedBytes", () => {
    expect(signedBytes(0)).toBe("no change");
    expect(signedBytes(1536)).toBe("+1.5 KB");
    expect(signedBytes(-1536)).toBe("−1.5 KB");
  });
});

describe("hygiene", () => {
  const h = (o: Partial<Hygiene>): Hygiene => ({ path: "/p", changed: 0, unpushed: 0, problem: null, ...o });
  it("never turns an unknown into zero", () => {
    expect(hygieneText(h({}))).toBe("no uncommitted changes · nothing unpushed");
    expect(hygieneText(h({ changed: 3, unpushed: 1 }))).toBe("3 files with uncommitted changes · 1 commit not pushed");
    expect(hygieneText(h({ unpushed: null }))).toBe("no uncommitted changes · no upstream to compare with");
    expect(hygieneText(h({ problem: "Not checked: x", changed: null, unpushed: null }))).toBe("Not checked: x");
    expect(needsAttention(h({ problem: "x", changed: 5 }))).toBe(false);
    expect(needsAttention(h({ changed: 1 }))).toBe(true);
    expect(needsAttention(h({ unpushed: 2 }))).toBe(true);
    expect(needsAttention(h({ unpushed: null }))).toBe(false);
  });
  it("sorts the most work first, problems last, input untouched", () => {
    const input = [h({ path: "/c" }), h({ path: "/b", changed: 1 }), h({ path: "/a", changed: 5, unpushed: 2 }), h({ path: "/d", problem: "p", changed: null, unpushed: null })];
    const copy = [...input];
    expect(sortHygiene(input).map((x) => x.path)).toEqual(["/a", "/b", "/c", "/d"]);
    expect(input).toEqual(copy);
  });
});

describe("search helpers", () => {
  it("cleans and gates the query", () => {
    expect(cleanQuery("  hello  ")).toBe("hello");
    expect(cleanQuery("x".repeat(5000)).length).toBe(200);
    expect(searchable("a")).toBe(false);
    expect(searchable("   a ")).toBe(false);
    expect(searchable("ab")).toBe(true);
    expect(searchable("")).toBe(false);
  });
  it("moveIndex wraps both ways and survives an empty list", () => {
    expect(moveIndex(0, 1, 3)).toBe(1);
    expect(moveIndex(2, 1, 3)).toBe(0);
    expect(moveIndex(0, -1, 3)).toBe(2);
    expect(moveIndex(5, 1, 0)).toBe(0);
    expect(moveIndex(0, -1, 1)).toBe(0);
    expect(moveIndex(0, 1_000_001, 3)).toBe(2); // 1,000,001 = 3 x 333,333 + 2
  });
  it("lists projects before files", () => {
    const rows = searchRows({ projects: [{ name: "P", path: "/p", stack: [], has_git: true }], files: [{ path: "/p/a.txt", size: 1, mtime: 1, score: 1 }] }, (p) => p.split("/").pop()!);
    expect(rows.map((r) => r.kind)).toEqual(["project", "file"]);
    expect(rows[1].label).toBe("a.txt");
  });
});
