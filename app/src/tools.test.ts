import { describe, expect, it } from "vitest";
import {
  cleanArchiveCheck, cleanOldReport, cleanProtected, importLine, archiveCheckHeadline, oldHeadline, ageLabel, SIZE_KEY, sizeFromSaved, SIZE_CHOICES, nextSize, sizeLabel,
  cleanProtectedLeftOut, nearNameTag,
} from "./tools";

describe("cleanOldReport", () => {
  it("keeps good rows and drops hostile ones", () => {
    const r = cleanOldReport({ files: [{ path: "/a/b.iso", size: 5, mtime: 1, age_days: 900 }, null, { path: 3 }, { path: "/x", size: NaN, mtime: 1, age_days: -1 }], total: "x", total_bytes: null, unknown_age: -4 });
    expect(r.files).toEqual([{ path: "/a/b.iso", size: 5, mtime: 1, age_days: 900 }, { path: "/x", size: 0, mtime: 1, age_days: 0 }]);
    expect(r.total).toBe(0); expect(r.total_bytes).toBe(0); expect(r.unknown_age).toBe(0);
  });
  it("copes with nothing at all", () => {
    for (const v of [null, undefined, 5, "x", [], {}]) expect(cleanOldReport(v).files).toEqual([]);
  });
  it("caps the rows it draws", () => {
    const many = Array.from({ length: 5000 }, (_, i) => ({ path: "/f" + i, size: 1, mtime: 1, age_days: 1 }));
    expect(cleanOldReport({ files: many, total: 5000 }).files.length).toBeLessThanOrEqual(500);
  });
});

describe("oldHeadline and ageLabel", () => {
  it("says how many, how big, and mentions what is not listed", () => {
    expect(oldHeadline({ files: [], total: 0, total_bytes: 0, unknown_age: 0 })).toBe("No big files untouched for that long.");
    expect(oldHeadline({ files: [{ path: "/a", size: 1, mtime: 1, age_days: 9 }], total: 1, total_bytes: 3 * 1024 ** 3, unknown_age: 0 })).toBe("1 big file untouched for that long, 3.0 GB in all.");
    expect(oldHeadline({ files: [], total: 7, total_bytes: 1024, unknown_age: 0 })).toContain("7 big files");
  });
  it("shows years for old files and days for newer ones", () => {
    expect(ageLabel(10)).toBe("10 days");
    expect(ageLabel(1)).toBe("1 day");
    expect(ageLabel(800)).toBe("2 years");
    expect(ageLabel(400)).toBe("1 year");
    expect(ageLabel(NaN)).not.toMatch(/NaN/);
  });
});

describe("cleanArchiveCheck and its headline", () => {
  const ok = { files: 3, ok: 3, missing: [], changed: [], unreadable: [], newly_fingerprinted: 3, rule_batches_skipped: 0, fingerprints_reset: 0, truncated: false };
  it("a clean archive is said to be clean", () => {
    expect(archiveCheckHeadline(cleanArchiveCheck(ok))).toBe("All 3 archived files are there and unchanged.");
    expect(archiveCheckHeadline(cleanArchiveCheck({ ...ok, files: 1, ok: 1 }))).toBe("The 1 archived file is there and unchanged.");
    expect(archiveCheckHeadline(cleanArchiveCheck({ ...ok, files: 0, ok: 0 }))).toBe("The archive holds nothing to check.");
  });
  it("problems are counted and never called 'repaired'", () => {
    const r = cleanArchiveCheck({ ...ok, ok: 0, missing: [{ path: "/a", batch_id: "b", detail: "gone" }], changed: [{ path: "/b", batch_id: "b", detail: "x" }, { path: "/c", batch_id: "b", detail: "y" }] });
    const h = archiveCheckHeadline(r);
    expect(h).toContain("3 problems");
    expect(h).toContain("Nothing was changed or repaired.");
    expect(h.toLowerCase()).not.toMatch(/was repaired|fixed|restored/);
  });
  it("hostile replies cannot crash the page", () => {
    for (const v of [null, 4, "s", [], { missing: "x", changed: [null, 5, { path: 1 }], files: "a" }]) {
      const r = cleanArchiveCheck(v);
      expect(Array.isArray(r.missing) && Array.isArray(r.changed) && Array.isArray(r.unreadable)).toBe(true);
      expect(archiveCheckHeadline(r)).not.toMatch(/NaN|undefined|null/);
    }
  });
});

describe("cleanProtected", () => {
  it("keeps only rows with a path", () => {
    expect(cleanProtected([{ path: "/a", exists: true }, { path: "/b" }, null, 5, { exists: true }, { path: "/c", exists: "yes" }])).toEqual([
      { path: "/a", exists: true }, { path: "/b", exists: false }, { path: "/c", exists: false },
    ]);
    expect(cleanProtected("x")).toEqual([]);
  });
  it("cleanProtectedLeftOut is a safe count", () => {
    expect(cleanProtectedLeftOut(3)).toBe(3);
    for (const v of [-1, NaN, "5", null, undefined, 1e300]) expect(cleanProtectedLeftOut(v)).toBe(0);
  });
});

describe("importLine", () => {
  it("says what was added and what was left out", () => {
    const l = importLine({ rules_added: 2, rules_skipped: 1, pins_added: 1, protected_added: 0, folders_missing: 3, channel_set: true });
    expect(l).toContain("2 rules");
    expect(l).toContain("switched off");
    expect(l).toContain("1 rule was skipped");
    expect(l).toContain("3 folders");
  });
  it("is calm about an empty file and about hostile values", () => {
    expect(importLine({ rules_added: 0, rules_skipped: 0, pins_added: 0, protected_added: 0, folders_missing: 0, channel_set: false })).toBe("Nothing new was added.");
    expect(importLine(null)).toBe("Nothing new was added.");
    expect(importLine({ rules_added: -5, pins_added: NaN })).not.toMatch(/NaN|-5/);
  });
});

describe("text size", () => {
  it("knows its three sizes and cycles through them", () => {
    expect(SIZE_CHOICES).toEqual(["normal", "large", "larger"]);
    expect(nextSize("normal")).toBe("large");
    expect(nextSize("large")).toBe("larger");
    expect(nextSize("larger")).toBe("normal");
  });
  it("anything unknown means normal", () => {
    for (const v of [null, undefined, "", "huge", "__proto__", 3, {}]) expect(sizeFromSaved(v)).toBe("normal");
    expect(sizeFromSaved("large")).toBe("large");
    expect(SIZE_KEY).toBe("nexus.textsize");
  });
  it("labels", () => {
    expect(sizeLabel("normal")).toBe("Text size: normal");
    expect(sizeLabel("larger")).toBe("Text size: larger");
  });
});

describe("nearNameTag", () => {
  it("names each kind of similar group", () => {
    expect(nearNameTag("VersionedName")).toBe("versions / copies");
    expect(nearNameTag("ArchiveBesideFolder")).toBe("archive beside folder");
    expect(nearNameTag("NearName")).toBe("almost the same name");
    expect(nearNameTag("Whatever")).toBe("versions / copies");
  });
});
