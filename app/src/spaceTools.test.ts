import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { __useCatalogue, setLang } from "./i18n";
import { asDiskMap, asTidy, boxStrength, breadcrumb, mapHeadline, parentWithin, sharePercent, tidyHeadline, tidyNote, type TidyReport } from "./spaceTools";

beforeEach(() => { __useCatalogue({}); setLang("en"); });
afterEach(() => { __useCatalogue(null); });

const item = (kind: string, path = "/a/x") => ({ path, kind, note: "n", modified: 5, target: null });
const rep = (o: Partial<TidyReport> = {}): TidyReport => ({ items: [], empty_folders: 0, zero_byte_files: 0, broken_links: 0, unreadable_folders: [], truncated: false, ...o });

describe("asTidy", () => {
  it("keeps good items and drops unknown kinds, missing paths and junk", () => {
    const r = asTidy({ items: [item("empty_folder"), item("zero_byte_file"), item("broken_link"), item("nonsense"), { kind: "empty_folder" }, null, 5, { path: "", kind: "empty_folder" }] });
    expect(r?.items.map((i) => i.kind)).toEqual(["empty_folder", "zero_byte_file", "broken_link"]);
  });
  it("is null for anything that is not an object", () => { for (const v of [null, undefined, 3, "x", []]) expect(asTidy(v)).toBeNull(); });
  it("counts at least what it kept, and trusts a larger count when the list was cut off", () => {
    const r = asTidy({ items: [item("empty_folder", "/a"), item("empty_folder", "/b")], empty_folders: 1, zero_byte_files: 7, truncated: true });
    expect(r?.empty_folders).toBe(2);
    expect(r?.zero_byte_files).toBe(7);
    expect(r?.truncated).toBe(true);
  });
  it("survives hostile values", () => {
    const r = asTidy({ items: [{ ...item("broken_link"), modified: "yesterday", target: 5, note: 9 }], empty_folders: -3, unreadable_folders: [1, "", "/x"] });
    expect(r?.items[0].modified).toBeNull();
    expect(r?.items[0].target).toBeNull();
    expect(r?.empty_folders).toBe(0);
    expect(r?.unreadable_folders).toEqual(["/x"]);
  });
});

describe("tidyHeadline", () => {
  it("says there is nothing to tidy, and counts with correct plurals", () => {
    expect(tidyHeadline(rep())).toContain("Nothing to tidy");
    const h = tidyHeadline(rep({ items: [item("empty_folder")], empty_folders: 2, zero_byte_files: 1, broken_links: 3 }));
    expect(h).toBe("Found 2 empty folders, 1 empty file, 3 broken links.");
    expect(tidyHeadline(rep({ items: [item("empty_folder")], empty_folders: 1 }))).toBe("Found 1 empty folder.");
  });
  it("warns about a cut-off list and unreadable folders", () => {
    const h = tidyHeadline(rep({ items: [item("zero_byte_file")], zero_byte_files: 9000, truncated: true, unreadable_folders: ["/a", "/b"] }));
    expect(h).toContain("More exist than are listed");
    expect(h).toContain("2 folders could not be read");
    expect(tidyHeadline(rep({ items: [item("zero_byte_file")], zero_byte_files: 1, unreadable_folders: ["/a"] }))).toContain("1 folder could not be read");
  });
});

describe("tidyNote", () => {
  it("is built from the kind, so it can be translated, and keeps the litter names", () => {
    expect(tidyNote({ ...item("broken_link"), note: "x", modified: null, target: null } as never)).toBe("A link whose target no longer exists.");
    expect(tidyNote({ ...item("zero_byte_file") } as never)).toBe("A file with nothing in it.");
    expect(tidyNote({ ...item("empty_folder"), note: "A folder with nothing in it." } as never)).toBe("A folder with nothing in it.");
    expect(tidyNote({ ...item("empty_folder"), note: "Holds nothing but .DS_Store, Thumbs.db." } as never)).toBe("Holds nothing but .DS_Store, Thumbs.db.");
  });
});

const map = (o: Record<string, unknown> = {}) => ({
  folder: "/scan", total_bytes: 100, total_files: 3, other_bytes: 0, other_count: 0, roots: ["/scan"],
  entries: [{ name: "a", path: "/scan/a", bytes: 70, files: 2, is_folder: true }, { name: "b.txt", path: "/scan/b.txt", bytes: 30, files: 1, is_folder: false }],
  boxes: [{ x: 0, y: 0, w: 70, h: 100 }, { x: 70, y: 0, w: 30, h: 100 }], ...o,
});

describe("asDiskMap", () => {
  it("accepts a good reply and keeps one box per entry", () => {
    const m = asDiskMap(map());
    expect(m?.entries).toHaveLength(2);
    expect(m?.boxes).toHaveLength(2);
  });
  it("is null without a folder or when not an object", () => {
    for (const v of [null, undefined, 4, "x", [], {}, { folder: "" }]) expect(asDiskMap(v)).toBeNull();
  });
  it("a missing or broken box becomes an empty box and the entry is still listed", () => {
    const m = asDiskMap(map({ boxes: [null] }));
    expect(m?.entries).toHaveLength(2);
    expect(m?.boxes[1]).toEqual({ x: 0, y: 0, w: 0, h: 0 });
    expect(m?.boxes[0]).toEqual({ x: 0, y: 0, w: 0, h: 0 });
  });
  it("boxes are clamped into the drawing area and never NaN", () => {
    const m = asDiskMap(map({ boxes: [{ x: -5, y: NaN, w: 500, h: Infinity }, { x: "a", y: 1, w: 2, h: 3 }] }));
    expect(m?.boxes[0]).toEqual({ x: 0, y: 0, w: 100, h: 0 });
    expect(m?.boxes[1].x).toBe(0);
  });
  it("entries without a path are dropped and the boxes stay lined up with the rest", () => {
    const m = asDiskMap(map({ entries: [null, { name: "x" }, { name: "keep", path: "/scan/keep", bytes: 5, files: 1, is_folder: false }], boxes: [{ x: 1, y: 1, w: 1, h: 1 }, { x: 2, y: 2, w: 2, h: 2 }, { x: 3, y: 3, w: 3, h: 3 }] }));
    expect(m?.entries.map((e) => e.name)).toEqual(["keep"]);
    expect(m?.boxes).toEqual([{ x: 3, y: 3, w: 3, h: 3 }]);
  });
  it("negative and text numbers become zero", () => {
    const m = asDiskMap(map({ total_bytes: -1, total_files: "9", entries: [{ name: "a", path: "/p", bytes: -5, files: "x", is_folder: "yes" }] }));
    expect(m?.total_bytes).toBe(0);
    expect(m?.total_files).toBe(0);
    expect(m?.entries[0]).toMatchObject({ bytes: 0, files: 0, is_folder: false });
  });
});

describe("breadcrumb and parentWithin", () => {
  it("builds the trail from the scanned folder down", () => {
    expect(breadcrumb("/home/me/scan/a/b", ["/home/me/scan"])).toEqual([
      { label: "scan", path: "/home/me/scan" }, { label: "a", path: "/home/me/scan/a" }, { label: "b", path: "/home/me/scan/a/b" },
    ]);
    expect(breadcrumb("/home/me/scan", ["/home/me/scan"])).toHaveLength(1);
  });
  it("works with Windows separators and keeps them", () => {
    const t = breadcrumb("C:\\Users\\me\\scan\\a\\b", ["C:\\Users\\me\\scan"]);
    expect(t.map((x) => x.label)).toEqual(["scan", "a", "b"]);
    expect(t[2].path).toBe("C:\\Users\\me\\scan\\a\\b");
    expect(t[1].path).toBe("C:\\Users\\me\\scan\\a");
  });
  it("uses the deepest scanned folder when scanned folders are nested", () => {
    expect(breadcrumb("/s/a/b", ["/s", "/s/a"]).map((x) => x.label)).toEqual(["a", "b"]);
  });
  it("a name that merely starts the same as a scanned folder is not inside it", () => {
    expect(breadcrumb("/scan_other/x", ["/scan"])).toEqual([{ label: "/scan_other/x", path: "/scan_other/x" }]);
  });
  it("up goes one folder, and stops at a scanned folder", () => {
    expect(parentWithin("/s/a/b", ["/s"])).toBe("/s/a");
    expect(parentWithin("/s/a", ["/s"])).toBe("/s");
    expect(parentWithin("/s", ["/s"])).toBeNull();
    expect(parentWithin("/elsewhere", ["/s"])).toBeNull();
    expect(parentWithin("C:\\s\\a", ["C:\\s"])).toBe("C:\\s");
    expect(parentWithin("/s/", ["/s"])).toBeNull();
  });
  it("is safe with no roots or an empty folder", () => {
    expect(breadcrumb("", [])).toEqual([{ label: "", path: "" }]);
    expect(parentWithin("", [])).toBeNull();
    expect(parentWithin("/a", [""])).toBeNull();
  });
});

describe("small helpers", () => {
  it("percent: one decimal under 10%, none above, zero total is 0%", () => {
    expect(sharePercent(5, 100)).toBe("5.0%");
    expect(sharePercent(50, 100)).toBe("50%");
    expect(sharePercent(1, 0)).toBe("0%");
    expect(sharePercent(0, 100)).toBe("0.0%");
  });
  it("box strength is between 0.1 and 1 and never NaN", () => {
    expect(boxStrength(100, 100)).toBe(1);
    expect(boxStrength(25, 100)).toBeCloseTo(0.5);
    expect(boxStrength(0, 100)).toBe(0.1);
    expect(boxStrength(5, 0)).toBe(0.1);
    expect(boxStrength(NaN, 10)).toBe(0.1);
    expect(boxStrength(1, 1e12)).toBe(0.1);
  });
  it("the headline says what is in the folder, or that it is empty", () => {
    const m = asDiskMap(map())!;
    expect(mapHeadline(m, (n) => `${n} B`)).toBe("100 B in 3 files.");
    expect(mapHeadline(asDiskMap(map({ entries: [] }))!, String)).toContain("Nothing in this folder");
  });
});
