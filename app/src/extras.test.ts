import { describe, expect, it } from "vitest";
import { cleanHistory, historyLine, historyArchivedLine, mergeDropped, SHORTCUTS, tabFromSaved, WHATS_NEW, whatsNewItems, updateOfferText, channelHelp, type HistoryRow } from "./extras";

const G = 1024 ** 3, D = 86400, NOW = 1_000_000_000;
const row = (o: Partial<HistoryRow> = {}): HistoryRow => ({ taken_at: NOW, files: 10, bytes: G, wasted: 0, files_delta: null, bytes_delta: null, wasted_delta: null, archived_files: 0, archived_bytes: 0, ...o });

describe("historyLine", () => {
  it("the first scan has nothing to compare with", () => {
    expect(historyLine(row())).toBe("First scan on record.");
  });
  it("says what grew and what shrank, in plain words", () => {
    expect(historyLine(row({ files_delta: 3, bytes_delta: 2 * G, wasted_delta: G }))).toBe("3 more files · +2.0 GB · duplicates +1.0 GB");
    expect(historyLine(row({ files_delta: -1, bytes_delta: -1024, wasted_delta: -G }))).toBe("1 fewer file · −1.0 KB · duplicates −1.0 GB");
    expect(historyLine(row({ files_delta: 0, bytes_delta: 0, wasted_delta: 0 }))).toBe("No change since the scan before.");
  });
  it("never prints NaN or undefined, even for hostile numbers", () => {
    for (const bad of [NaN, Infinity, -Infinity, 1e300]) {
      const s = historyLine(row({ files_delta: bad as number, bytes_delta: bad as number, wasted_delta: bad as number }));
      expect(s).not.toMatch(/NaN|undefined|Infinity/);
    }
  });
});

describe("historyArchivedLine", () => {
  it("is empty when nothing was archived", () => {
    expect(historyArchivedLine(row())).toBe("");
  });
  it("names the files and size archived since the scan before", () => {
    expect(historyArchivedLine(row({ archived_files: 2, archived_bytes: 3 * G }))).toBe("2 files archived since then (3.0 GB).");
    expect(historyArchivedLine(row({ archived_files: 1, archived_bytes: 5 }))).toBe("1 file archived since then (5 B).");
  });
});

describe("mergeDropped", () => {
  it("adds new folders once, keeps the order, and says how many were added", () => {
    expect(mergeDropped(["/a"], ["/b", "/a", "/c"], 50)).toEqual({ folders: ["/a", "/b", "/c"], added: 2, full: false });
  });
  it("compares Windows paths without regard to case or slash direction", () => {
    expect(mergeDropped(["C:\\Users\\Me"], ["c:/users/me", "D:\\x"], 50)).toEqual({ folders: ["C:\\Users\\Me", "D:\\x"], added: 1, full: false });
  });
  it("stops at the limit and says the list is full", () => {
    const r = mergeDropped(["/a", "/b"], ["/c", "/d"], 3);
    expect(r.folders).toEqual(["/a", "/b", "/c"]);
    expect(r.full).toBe(true);
    expect(r.added).toBe(1);
  });
  it("ignores empty and non-string entries a hostile reply might hold", () => {
    expect(mergeDropped([], ["", null as unknown as string, 5 as unknown as string, "/ok"], 50).folders).toEqual(["/ok"]);
    expect(mergeDropped([], null as unknown as string[], 50)).toEqual({ folders: [], added: 0, full: false });
  });
});

describe("tabFromSaved", () => {
  const ok = new Set(["home", "dupes", "rules", "verify"]);
  it("returns a saved tab that is allowed and available", () => {
    expect(tabFromSaved("rules", ok)).toBe("rules");
  });
  it("falls back to home for anything else, including tabs that need a scan first", () => {
    for (const s of [null, "", "nope", "__proto__", "constructor", "history ", "DUPES", 5 as unknown as string]) expect(tabFromSaved(s as string | null, ok)).toBe("home");
  });
});

describe("shortcuts", () => {
  it("has the search shortcut and the help shortcut, each with a plain description", () => {
    const keys = SHORTCUTS.map((s) => s.keys.join("+"));
    expect(keys).toContain("Mod+K");
    expect(keys).toContain("?");
    expect(SHORTCUTS.every((s) => s.what.length > 3 && s.keys.length > 0)).toBe(true);
    expect(new Set(keys).size).toBe(keys.length);
  });
});

describe("what's new", () => {
  it("lists the changes of this version, each one short and in plain words", () => {
    const items = whatsNewItems();
    expect(items.length).toBeGreaterThanOrEqual(5);
    for (const i of items) { expect(i.length).toBeGreaterThan(10); expect(i.length).toBeLessThan(200); }
    expect(WHATS_NEW.length).toBe(items.length);
  });
});

describe("updateOfferText", () => {
  const base = { current: "0.5.2-beta.2", latest: "v0.6.0-beta.1", newer: true, is_beta: true, no_stable: false, page: "x", message: "" };
  it("tells the user a beta is a test version and that they may decline", () => {
    const s = updateOfferText(base);
    expect(s).toContain("v0.6.0-beta.1");
    expect(s.toLowerCase()).toContain("beta");
    expect(s.toLowerCase()).toContain("test version");
    expect(s.toLowerCase()).toContain("up to you");
  });
  it("a final release is not called a beta", () => {
    const s = updateOfferText({ ...base, current: "0.5.0", latest: "v0.6.0", is_beta: false });
    expect(s.toLowerCase()).not.toContain("beta");
    expect(s).toContain("v0.6.0");
  });
  it("covers up to date, nothing stable yet, and unreadable", () => {
    expect(updateOfferText({ ...base, newer: false, is_beta: false })).toContain("latest version");
    expect(updateOfferText({ ...base, newer: false, latest: null, no_stable: true, is_beta: false }).toLowerCase()).toContain("no stable release");
    expect(updateOfferText({ ...base, newer: false, latest: null, is_beta: false })).toContain("Could not read");
  });
});

describe("channelHelp", () => {
  it("explains both choices", () => {
    expect(channelHelp("stable").toLowerCase()).toContain("final releases only");
    expect(channelHelp("beta").toLowerCase()).toContain("test versions");
  });
});

describe("cleanHistory", () => {
  it("keeps good rows, newest first as given, and drops anything that is not a row with a time", () => {
    const good = row({ taken_at: 5 });
    expect(cleanHistory([good, null, 5, "x", {}, { taken_at: "z" }, { taken_at: NaN }, { taken_at: Infinity }])).toEqual([good]);
    expect(cleanHistory(null)).toEqual([]);
    expect(cleanHistory({ taken_at: 1 })).toEqual([]);
  });
  it("turns every number it cannot trust into 0 or null so the screen can never crash or print NaN", () => {
    const [r] = cleanHistory([{ taken_at: 1, files: NaN, bytes: null, wasted: "9", files_delta: "a", bytes_delta: 1e300, wasted_delta: Infinity, archived_files: -3, archived_bytes: {} }]);
    expect(r).toEqual({ taken_at: 1, files: 0, bytes: 0, wasted: 0, files_delta: null, bytes_delta: null, wasted_delta: null, archived_files: 0, archived_bytes: 0 });
    expect(historyLine(r)).toBe("First scan on record.");
    expect(historyArchivedLine(r)).toBe("");
  });
  it("never lets a hostile list grow without bound", () => {
    expect(cleanHistory(Array.from({ length: 5000 }, (_, i) => row({ taken_at: i + 1 }))).length).toBe(100);
  });
});
