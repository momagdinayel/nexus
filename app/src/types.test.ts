import { describe, expect, it } from "vitest";
import { journalFiles, type Journal, type PlannedMove } from "./types";

const mv = (from: string): PlannedMove => ({ from, to: "/archive/" + from, size: 1 });
const journal = (over: Partial<Journal>): Journal => ({ batch_id: "b", created_at: 1, moves: [], undone: false, ...over });

describe("journalFiles (what History lists for a batch)", () => {
  it("lists everything the batch moved, even after an undo emptied `moves`", () => {
    const j = journal({ undone: true, moves: [], moved: [mv("/a"), mv("/b")] });
    expect(journalFiles(j).map((m) => m.from)).toEqual(["/a", "/b"]);
  });
  it("prefers the full record while a batch is only partly undone", () => {
    const j = journal({ moves: [mv("/a")], moved: [mv("/a"), mv("/b")] });
    expect(journalFiles(j)).toHaveLength(2);
  });
  it("falls back to `moves` for journals written before `moved` existed", () => {
    expect(journalFiles(journal({ moves: [mv("/a")] }))).toHaveLength(1);
  });
  it("is empty for an empty batch", () => {
    expect(journalFiles(journal({}))).toEqual([]);
  });
});
