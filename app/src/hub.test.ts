import { describe, expect, it } from "vitest";
import { agoLabel, changedLabel, gitLabel, repeatsOf, sortProjects, type ProjectCard } from "./hub";

const card = (o: Partial<ProjectCard>): ProjectCard => ({
  name: "p", path: "/p", stack: [], has_git: true, branch: "main", detached: false, remote: null, last_modified: 0, ...o,
});
const NOW = 1_000_000_000;
const D = 86400;

describe("agoLabel", () => {
  it("covers every range, and unknown", () => {
    expect(agoLabel(null, NOW)).toBe("unknown");
    expect(agoLabel(NOW - 100, NOW)).toBe("today");
    expect(agoLabel(NOW + 5 * D, NOW)).toBe("today");
    expect(agoLabel(NOW - D, NOW)).toBe("yesterday");
    expect(agoLabel(NOW - 7 * D, NOW)).toBe("7 days ago");
    expect(agoLabel(NOW - 90 * D, NOW)).toBe("3 months ago");
    expect(agoLabel(NOW - 800 * D, NOW)).toBe("2 years ago");
  });
});

describe("changedLabel", () => {
  it("reads as a sentence with and without a date", () => {
    expect(changedLabel(null, NOW)).toBe("change date unknown");
    expect(changedLabel(NOW - 3 * D, NOW)).toBe("changed 3 days ago");
  });
});

describe("sortProjects", () => {
  it("newest first, unknown dates last, ties by name, input untouched", () => {
    const input = [card({ name: "b", last_modified: 5 }), card({ name: "x", last_modified: null }), card({ name: "a", last_modified: 5 }), card({ name: "n", last_modified: 9 })];
    const copy = [...input];
    expect(sortProjects(input).map((p) => p.name)).toEqual(["n", "a", "b", "x"]);
    expect(input).toEqual(copy);
  });
});

describe("gitLabel", () => {
  it("says what is true", () => {
    expect(gitLabel(card({ has_git: false, branch: null }))).toBe("not under git");
    expect(gitLabel(card({ branch: "feature/x" }))).toBe("feature/x");
    expect(gitLabel(card({ branch: null, detached: true }))).toBe("detached HEAD");
    expect(gitLabel(card({ branch: null, detached: false }))).toBe("git (branch unknown)");
  });
});

describe("repeatsOf", () => {
  it("matches only listed paths", () => {
    const r = [{ name: "a", paths: ["/x/a", "/y/a"] }];
    expect(repeatsOf(card({ path: "/y/a" }), r)).toBe(r[0]);
    expect(repeatsOf(card({ path: "/z/a" }), r)).toBeUndefined();
  });
});
