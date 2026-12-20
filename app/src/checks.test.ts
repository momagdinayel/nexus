import { describe, expect, it } from "vitest";
import {
  undoFailureNote, countFrom, asStrings, sanitizeScan, asRulesState, asList, withLists, countHidden, backupHeadline, cleanProfileName, groupFindings, imageGroupLabel, imageGroupSavings, imageHeadline, leakHeadline,
  profileLine, profileProblem, riskCounts, type BackupItem, type ImageGroup, type ProfileView,
} from "./checks";

const item = (risk: BackupItem["risk"]): BackupItem => ({ path: "/p", name: "p", risk, reasons: ["r"] });
const NOW = 1_000_000_000, D = 86400;

describe("backup headline", () => {
  it("counts and words every mix honestly", () => {
    expect(backupHeadline([])).toBe("No projects in the last scan.");
    expect(backupHeadline([item("ok"), item("ok")])).toBe("Every project has another copy and nothing waiting to be saved.");
    expect(backupHeadline([item("at_risk"), item("at_risk"), item("ok")])).toBe("2 projects may exist only on this computer.");
    expect(backupHeadline([item("at_risk"), item("watch"), item("unknown")])).toBe("1 project may exist only on this computer, 1 worth a look, 1 could not be checked.");
    expect(backupHeadline([item("unknown")])).toBe("1 could not be checked.");
    expect(riskCounts([item("watch"), item("watch")])).toEqual({ at_risk: 0, unknown: 0, watch: 2, ok: 0 });
    // never claims a backup state it cannot know
    for (const mix of [[item("ok")], [item("at_risk")], [item("watch")]]) expect(backupHeadline(mix).toLowerCase()).not.toContain("not backed up");
  });
});

describe("images", () => {
  const g = (sizes: number[], ident = false): ImageGroup => ({
    members: sizes.map((s, i) => ({ path: `/p${i}.png`, size: s, width: 10, height: 10, mtime: 1 })), looks_identical: ident, max_distance: 0,
  });
  it("savings leave the first (biggest) picture alone", () => {
    expect(imageGroupSavings(g([100, 40, 10]))).toBe(50);
    expect(imageGroupSavings(g([100]))).toBe(0);
    expect(imageGroupSavings(g([]))).toBe(0);
  });
  it("headlines and labels never overclaim", () => {
    const empty = { groups: [], images_checked: 1, images_unreadable: 0, images_unsupported: 0, images_flat: 0, truncated: false };
    expect(imageHeadline(empty)).toBe("No look-alike pictures among 1 picture.");
    expect(imageHeadline({ ...empty, images_checked: 0 })).toBe("No look-alike pictures among 0 pictures.");
    expect(imageHeadline({ ...empty, groups: [g([2048, 1024])] })).toBe("1 group of look-alike pictures; the extra copies take 1.0 KB.");
    // photos that were not looked at are never hidden behind "none found"
    expect(imageHeadline({ ...empty, images_unsupported: 500, images_checked: 0 })).toBe("No look-alike pictures among 0 pictures that NEXUS can open. 500 photos in HEIC or camera RAW formats were not checked.");
    expect(imageHeadline({ ...empty, images_unsupported: 1 })).toContain("1 photo in HEIC");
    expect(imageGroupLabel(g([1, 1], true))).toBe("Look identical");
    expect(imageGroupLabel(g([1, 1], false))).toContain("not exactly the same");
  });
});

describe("leaks", () => {
  it("groups by file in order and words the headline", () => {
    const f = [{ path: "/b", line: 9, kind: "k" }, { path: "/a", line: 5, kind: "k" }, { path: "/a", line: 2, kind: "k" }];
    expect(groupFindings(f).map((x) => [x.path, x.items.map((i) => i.line)])).toEqual([["/a", [2, 5]], ["/b", [9]]]);
    expect(groupFindings([])).toEqual([]);
    expect(leakHeadline({ findings: [], files_checked: 12, files_skipped: 3, truncated: false })).toBe("No likely secrets in 12 files. This is a hint, not a guarantee.");
    expect(leakHeadline({ findings: f, files_checked: 12, files_skipped: 0, truncated: false })).toBe("3 possible secrets in 2 files. Values are never shown.");
    expect(leakHeadline({ findings: f.slice(0, 1), files_checked: 1, files_skipped: 0, truncated: true })).toContain("more exist than are shown");
  });
});

describe("profiles", () => {
  const p = (o: Partial<ProfileView>): ProfileView => ({ name: "Work", folders: ["/a", "/b"], schedule: "daily", last_scanned: null, missing: [], ...o });
  it("describes a profile truthfully", () => {
    expect(profileLine(p({}), NOW)).toBe("2 folders · never scanned");
    expect(profileLine(p({ last_scanned: NOW - 3 * D, folders: ["/a"] }), NOW)).toBe("1 folder · scanned 3 days ago");
    expect(profileLine(p({ missing: ["/b"] }), NOW)).toBe("2 folders · never scanned · 1 folder not found");
  });
  it("cleans names and says why a profile cannot be saved", () => {
    expect(cleanProfileName("  Work\u0000\n ")).toBe("Work");
    expect(cleanProfileName("x".repeat(100)).length).toBe(40);
    expect(cleanProfileName("   ")).toBe("");
    expect(profileProblem("", ["/a"])).toBe("Give the profile a name.");
    expect(profileProblem("  \n", ["/a"])).toBe("Give the profile a name.");
    expect(profileProblem("Work", [])).toBe("Add at least one folder first.");
    expect(profileProblem("Work", ["/a"])).toBeNull();
  });
});

describe("countHidden", () => {
  it("counts only selections that no visible list shows", () => {
    expect(countHidden(new Set(["/a", "/b", "/c"]), new Set(["/a", "/c"]))).toBe(1);
    expect(countHidden([], new Set(["/a"]))).toBe(0);
    expect(countHidden(["/a"], new Set())).toBe(1);
    expect(countHidden(new Set(["/a"]), new Set(["/a", "/z"]))).toBe(0);
  });
});

describe("untrusted replies", () => {
  it("asList turns anything that is not a list into an empty list", () => {
    expect(asList<number>([1, 2])).toEqual([1, 2]);
    for (const bad of [null, undefined, 0, "x", {}, { length: 3 }, true]) expect(asList(bad)).toEqual([]);
  });
  it("withLists keeps an object, fixes its list fields, and refuses non-objects", () => {
    expect(withLists<{ a: number[]; n: number }>({ a: [1], n: 5 }, ["a"])).toEqual({ a: [1], n: 5 });
    expect(withLists<{ a: number[] }>({ a: "oops" }, ["a"])).toEqual({ a: [] });
    expect(withLists<{ a: number[] }>({}, ["a"])).toEqual({ a: [] });
    for (const bad of [null, undefined, 3, "s", [1, 2]]) expect(withLists(bad, [])).toBeNull();
    const input = { a: "x" };
    withLists<{ a: number[] }>(input, ["a"]);
    expect(input).toEqual({ a: "x" }); // the reply object is not changed in place
  });
});

describe("asRulesState", () => {
  it("never lets a strange reply blank the Rules screen", () => {
    expect(asRulesState({ rules: [1], error: null })).toEqual({ rules: [1], error: null });
    expect(asRulesState({ rules: [], error: "bad file" })).toEqual({ rules: [], error: "bad file" });
    for (const bad of [null, undefined, 5, "x", [], { rules: "no" }, { rules: null, error: 7 }]) {
      const r = asRulesState(bad);
      expect(Array.isArray(r.rules)).toBe(true);
      expect(r.error === null || typeof r.error === "string").toBe(true);
    }
  });
});

describe("sanitizeScan and friends", () => {
  it("makes every list a list and keeps what is good", () => {
    const s = sanitizeScan<any>({ files_scanned: 5, projects: [{ name: "a" }, null], duplicates: { groups: "no" }, changes: { new_large: null }, disk: null });
    expect(s.projects).toEqual([{ name: "a" }]);
    expect(s.duplicates.groups).toEqual([]);
    expect(s.changes.new_large).toEqual([]);
    expect(s.changes.grown).toEqual([]);
    expect(s.disk).toEqual({ total: 0, free: 0, level: "unknown" });
    expect(s.files_scanned).toBe(5);
    expect(s.walk_ms).toBe(0);
    for (const k of ["skipped", "roots", "similar", "repeated_projects", "secret_name_warnings", "duplicate_folders", "biggest_folders"]) expect(s[k]).toEqual([]);
  });
  it("refuses an answer that is not an object, with a readable message", () => {
    for (const bad of [null, undefined, 5, "x", []]) expect(() => sanitizeScan(bad)).toThrow(/could not read/);
  });
  it("does not change the reply it was given", () => {
    const input = { projects: [null] } as any;
    sanitizeScan(input);
    expect(input.projects).toEqual([null]);
  });
  it("asList drops empty entries, asStrings keeps only real text", () => {
    expect(asList([1, null, undefined, 0, "", false])).toEqual([1, 0, "", false]);
    expect(asStrings(["/a", "", null, 5, "/b"])).toEqual(["/a", "/b"]);
    expect(asStrings("nope")).toEqual([]);
  });
});

describe("withLists fills numbers too", () => {
  it("makes missing or odd numeric fields zero", () => {
    const r = withLists<{ a: number[]; n: number; m: number }>({ a: [1], n: "x", m: NaN }, ["a"], ["n", "m"])!;
    expect(r).toEqual({ a: [1], n: 0, m: 0 });
    expect(withLists<{ n: number }>({ n: 7 }, [], ["n"])).toEqual({ n: 7 });
    expect(withLists<{ n: number }>({}, [], ["n"])).toEqual({ n: 0 });
  });
});

describe("countFrom", () => {
  it("returns a count only for a real non-negative number", () => {
    expect(countFrom({ changed: 3 }, "changed")).toBe(3);
    expect(countFrom({ changed: 0 }, "changed")).toBe(0);
    for (const bad of [null, undefined, 5, "x", {}, { changed: "3" }, { changed: -1 }, { changed: NaN }, { changed: Infinity }]) expect(countFrom(bad, "changed")).toBeNull();
  });
});

describe("undoFailureNote", () => {
  it("says nothing when everything was restored", () => {
    expect(undoFailureNote([])).toBe("");
  });
  it("names the real cause instead of always blaming an existing file", () => {
    expect(undoFailureNote([{ reason: "destination already exists" }])).toContain("already in the original place");
    const gone = undoFailureNote([{ reason: "archived copy is missing" }, { reason: "archived copy is missing" }]);
    expect(gone).toContain("2 could not be restored");
    expect(gone).toContain("missing");
    expect(gone).not.toContain("already");
    expect(undoFailureNote([{ reason: "the archived file is not the size NEXUS recorded (it was changed), so it was not moved" }])).toContain("changed");
    expect(undoFailureNote([{ reason: "what is at the archived place is not a plain file, so it was not moved" }])).toContain("changed");
  });
  it("lists every cause when they differ, and never crashes on an odd reason", () => {
    const t = undoFailureNote([{ reason: "destination already exists" }, { reason: "archived copy is missing" }]);
    expect(t).toContain("already in the original place");
    expect(t).toContain("missing");
    expect(undoFailureNote([{ reason: "" }, { reason: "weird" }])).toContain("2 could not be restored");
  });
});
