import { describe, expect, it } from "vitest";
import { chooseKeeper, planKeepRule, type KeepContext } from "./keepRules";
import type { DupeGroup, Project } from "./types";

const group = (paths: string[]): DupeGroup => ({ hash: paths.join("|"), size: 1, paths, wasted_bytes: 1, noise: false });
const project = (path: string): Project => ({ name: "p", path, stack: [], has_git: true });
const ctx = (mtimes: Record<string, number> = {}, projects: Project[] = []): KeepContext => ({
  mtimes: new Map(Object.entries(mtimes)),
  projects,
});

describe("keep rule: oldest", () => {
  it("keeps the copy with the lowest modified time", () => {
    expect(chooseKeeper("oldest", group(["/a/x", "/a/b/x"]), ctx({ "/a/x": 100, "/a/b/x": 50 }))).toBe("/a/b/x");
  });
  it("does not guess on a tie", () => {
    expect(chooseKeeper("oldest", group(["/a/b/x", "/c/x"]), ctx({ "/a/b/x": 50, "/c/x": 50 }))).toBeNull();
  });
  it("does not guess when any date is unknown (it could be the oldest)", () => {
    expect(chooseKeeper("oldest", group(["/a/x", "/z/unknown"]), ctx({ "/a/x": 100 }))).toBeNull();
  });
  it("treats a modified time of 0 as a real date, not as missing", () => {
    expect(chooseKeeper("oldest", group(["/a", "/b"]), ctx({ "/a": 0, "/b": 5 }))).toBe("/a");
  });
});

describe("keep rule: shortest path", () => {
  it("keeps the shortest path", () => {
    expect(chooseKeeper("shortest", group(["/a/b/x", "/a/x"]), ctx())).toBe("/a/x");
  });
  it("does not guess when two paths are equally short", () => {
    expect(chooseKeeper("shortest", group(["/a/x", "/b/x"]), ctx())).toBeNull();
  });
});

describe("keep rule: inside a project", () => {
  const pr = [project("/proj")];
  it("keeps the one copy inside a project", () => {
    expect(chooseKeeper("project", group(["/proj/f", "/tmp/f"]), ctx({}, pr))).toBe("/proj/f");
  });
  it("does not guess when two copies are inside projects", () => {
    expect(chooseKeeper("project", group(["/proj/f", "/proj/sub/f"]), ctx({}, pr))).toBeNull();
  });
  it("does not guess when no copy is inside a project", () => {
    expect(chooseKeeper("project", group(["/x/f", "/y/f"]), ctx({}, pr))).toBeNull();
  });
  it("does not treat /projx as inside /proj", () => {
    expect(chooseKeeper("project", group(["/projx/f", "/tmp/f"]), ctx({}, pr))).toBeNull();
  });
  it("understands Windows separators", () => {
    expect(chooseKeeper("project", group(["C:\\proj\\f", "C:\\tmp\\f"]), ctx({}, [project("C:\\proj")]))).toBe("C:\\proj\\f");
  });
});

describe("planKeepRule", () => {
  it("counts decided and skipped groups", () => {
    const r = planKeepRule("shortest", [group(["/a/x", "/a/b/x"]), group(["/a/x", "/b/x"])], ctx());
    expect(r.keepers.size).toBe(1);
    expect(r.skipped).toBe(1);
  });
  it("returns nothing for an empty list", () => {
    const r = planKeepRule("oldest", [], ctx());
    expect(r.keepers.size).toBe(0);
    expect(r.skipped).toBe(0);
  });
  it("never picks a keeper that is not one of the group's own paths", () => {
    const gs = [group(["/a/b/x", "/a/x"]), group(["/p/1", "/q/22"])];
    const r = planKeepRule("shortest", gs, ctx());
    for (const g of gs) {
      const k = r.keepers.get(g.hash);
      if (k) expect(g.paths).toContain(k);
    }
  });
});

describe("keep rules with a very large group", () => {
  // Math.min(...array) throws "Maximum call stack size exceeded" once the array has ~100,000
  // entries; a cache folder can hold that many identical tiny files.
  const N = 250_000;
  const paths = Array.from({ length: N }, (_, i) => (i === 7 ? "/c/f7" : `/c/f${i}x`));
  const g = { hash: "h", size: 1, wasted_bytes: N, paths, noise: false } as never;
  const mtimes = new Map(paths.map((p, i) => [p, 1000 + i] as [string, number]));
  it("the shortest-path rule still answers", () => {
    expect(chooseKeeper("shortest", g, { mtimes, projects: [] })).toBe("/c/f7");
  });
  it("the oldest rule still answers", () => {
    expect(chooseKeeper("oldest", g, { mtimes, projects: [] })).toBe("/c/f0x");
  });
  it("and still refuses to guess on a tie at that size", () => {
    const tied = new Map(paths.map((p) => [p, 5] as [string, number]));
    expect(chooseKeeper("oldest", g, { mtimes: tied, projects: [] })).toBeNull();
  });
});
