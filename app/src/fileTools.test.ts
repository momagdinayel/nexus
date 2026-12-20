import { describe, expect, it } from "vitest";
import {
  asArchivedHits, asRebuildable, asVerify, clampDays, clampMb, findHeadline, idleLabel, kindLabel, rebuildableHeadline, verifyHeadline, verifySections,
  type VerifyReport,
} from "./fileTools";

const base = (o: Partial<VerifyReport> = {}): VerifyReport => ({
  original: "/a", copy: "/b", files_in_original: 3, files_in_copy: 3, same: 3, missing: [], different: [], extra: [], unchecked: [],
  unreadable_folders: [], identical: true, incomplete: false, truncated: false, ...o,
});
const d = (path: string, detail = "x") => ({ path, detail });

describe("asVerify", () => {
  it("accepts a good reply", () => {
    const r = asVerify({ ...base(), original: "/o" });
    expect(r?.identical).toBe(true);
    expect(r?.original).toBe("/o");
  });
  it("is not fooled by a reply that claims 'identical' while listing differences", () => {
    expect(asVerify({ ...base({ missing: [d("gone.txt")] }), identical: true })?.identical).toBe(false);
    expect(asVerify({ ...base({ extra: [d("e.txt")] }), identical: true })?.identical).toBe(false);
    expect(asVerify({ ...base({ different: [d("c.txt")] }), identical: true })?.identical).toBe(false);
  });
  it("never reads as identical when something could not be checked or read", () => {
    const a = asVerify({ ...base({ unchecked: [d("locked.txt")] }), identical: true, incomplete: false });
    expect(a?.identical).toBe(false);
    expect(a?.incomplete).toBe(true);
    const b = asVerify({ ...base({ unreadable_folders: ["/b/locked"] }), identical: true, incomplete: false });
    expect(b?.identical).toBe(false);
    expect(b?.incomplete).toBe(true);
  });
  it("does not treat a missing or empty reply as 'identical'", () => {
    for (const v of [null, undefined, 5, "yes", [], true]) expect(asVerify(v)).toBeNull();
    const empty = asVerify({});
    expect(empty?.identical).toBe(false);
    expect(empty?.same).toBe(0);
  });
  it("drops malformed entries and survives hostile values", () => {
    const r = asVerify({ missing: [null, 5, { path: 3 }, { path: "" }, { path: "ok.txt" }, { path: "p", detail: 9 }], same: -4, files_in_copy: "7", unreadable_folders: [1, "/x"] });
    expect(r?.missing.map((m) => m.path)).toEqual(["ok.txt", "p"]);
    expect(r?.same).toBe(0);
    expect(r?.files_in_copy).toBe(0);
    expect(r?.unreadable_folders).toEqual(["/x"]);
  });
});

describe("verifyHeadline", () => {
  it("says the copy matches only when it does, with a correct singular", () => {
    expect(verifyHeadline(base({ same: 1 }))).toContain("all 1 file is identical");
    expect(verifyHeadline(base({ same: 1234 }))).toContain("all 1,234 files are identical");
  });
  it("counts each kind of difference", () => {
    const t = verifyHeadline(base({ identical: false, missing: [d("a"), d("b")], different: [d("c")], extra: [d("e")], unchecked: [d("u")] }));
    expect(t).toContain("2 missing from the copy");
    expect(t).toContain("1 different");
    expect(t).toContain("1 only in the copy");
    expect(t).toContain("1 could not be checked");
    expect(t).not.toContain("matches");
  });
  it("marks a cut-off list and warns about unreadable folders", () => {
    expect(verifyHeadline(base({ identical: false, missing: [d("a")], truncated: true }))).toContain("1+ missing");
    const t = verifyHeadline(base({ identical: false, unreadable_folders: ["/x", "/y"] }));
    expect(t).toContain("2 folders could not be read");
    expect(t).toContain("incomplete");
    expect(verifyHeadline(base({ identical: false, unreadable_folders: ["/x"] }))).toContain("1 folder could not be read");
  });
});

describe("verifySections", () => {
  it("puts what is wrong with the copy first and leaves out empty sections", () => {
    const s = verifySections(base({ missing: [d("a")], extra: [d("e")], different: [d("c")] }));
    expect(s.map((x) => x.id)).toEqual(["missing", "different", "extra"]);
    expect(verifySections(base())).toEqual([]);
  });
});

describe("archived hits", () => {
  const good = { batch_id: "1-ab", original: "/o/a.txt", archived: "/arch/a.txt", size: 5, archived_at: 100, label: "Rules: PDFs", missing: false };
  it("keeps good entries and drops ones that cannot be restored", () => {
    const h = asArchivedHits([good, null, 3, { batch_id: "", original: "/x" }, { batch_id: "1", original: "" }, { original: "/x" }, { ...good, size: -1, label: 5, missing: "yes" }]);
    expect(h).toHaveLength(2);
    expect(h[1].size).toBe(0);
    expect(h[1].label).toBeNull();
    expect(h[1].missing).toBe(false);
  });
  it("is empty for anything that is not a list", () => {
    for (const v of [null, undefined, {}, "x", 4]) expect(asArchivedHits(v)).toEqual([]);
  });
  it("words the result honestly, including a removed copy", () => {
    const h = asArchivedHits([good, { ...good, missing: true }]);
    expect(findHeadline("budget", [])).toBe("Nothing archived matches “budget”.");
    expect(findHeadline("budget", h.slice(0, 1))).toBe("1 archived file matches.");
    expect(findHeadline("budget", h)).toContain("2 archived files match.");
    expect(findHeadline("budget", h)).toContain("1 has no archived copy any more");
    expect(findHeadline("  ", h)).toBe("");
    expect(findHeadline("x".repeat(500), [])).toContain("x".repeat(80));
    expect(findHeadline("x".repeat(500), []).length).toBeLessThan(140);
  });
});

describe("rebuildable", () => {
  const item = { path: "/p/node_modules", kind: "node_modules", project: "/p", bytes: 2048, files: 3, size_is_lower_bound: false, project_last_touched: 1, days_idle: 400, regenerate: "npm ci" };
  it("normalises a reply and recomputes the total from the items it keeps", () => {
    const r = asRebuildable({ items: [item, null, { path: "" }, { ...item, path: "/q/target", bytes: 1000, kind: "rust_target" }, { ...item, path: "/z", bytes: -5 }], total_bytes: 999999999, age_unknown: 2 });
    expect(r?.items).toHaveLength(3);
    expect(r?.total_bytes).toBe(2048 + 1000 + 0);
    expect(r?.age_unknown).toBe(2);
  });
  it("is null for a reply that is not an object", () => {
    for (const v of [null, undefined, 1, "x", []]) expect(asRebuildable(v)).toBeNull();
    expect(asRebuildable({})?.items).toEqual([]);
  });
  it("says what an unknown kind is without crashing", () => {
    expect(kindLabel("node_modules")).toBe("Node packages");
    expect(kindLabel("something_new")).toBe("Build folder");
    expect(kindLabel("__proto__")).toBe("Build folder");
    expect(kindLabel("constructor")).toBe("Build folder");
  });
  it("describes idleness in plain steps", () => {
    expect(idleLabel(0)).toBe("touched today");
    expect(idleLabel(1)).toBe("idle 1 day");
    expect(idleLabel(45)).toBe("idle 45 days");
    expect(idleLabel(200)).toBe("idle 7 months");
    expect(idleLabel(1000)).toBe("idle 3 years");
  });
  it("words the headline, never promising anything was removed", () => {
    const r = asRebuildable({ items: [item] })!;
    const t = rebuildableHeadline(r, (n) => `${n} B`);
    expect(t).toContain("1 folder, 2048 B");
    expect(t).toContain("never deletes");
    expect(rebuildableHeadline(asRebuildable({ items: [] })!, String)).toContain("No rebuildable folders");
    expect(rebuildableHeadline({ ...r, items: [item, item], truncated: true }, String)).toContain("2+ folders");
  });
  it("clamps the two filters", () => {
    expect(clampDays("90")).toBe(90);
    expect(clampDays("-5")).toBe(0);
    expect(clampDays("abc")).toBe(90);
    expect(clampDays("1e9")).toBe(36_500);
    expect(clampDays(12.9)).toBe(12);
    expect(clampMb("")).toBe(0);
    expect(clampMb("x")).toBe(50);
    expect(clampMb("99999999999")).toBe(1_000_000);
    expect(clampMb(-1)).toBe(0);
  });
});
