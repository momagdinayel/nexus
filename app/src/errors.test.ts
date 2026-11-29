import { describe, expect, it } from "vitest";
import { explainError, type Action } from "./errors";

describe("explainError: known causes", () => {
  it("explains permission errors in plain words and hides the OS text", () => {
    const out = explainError("copy: Permission denied (os error 13)", "archive");
    expect(out).toContain("not allowed");
    expect(out).not.toContain("os error");
  });
  it("still recognises permission errors inside the backend's wrapper text", () => {
    expect(explainError("remove original after verified copy: Permission denied (os error 13)", "archive")).toContain("not allowed");
  });
  it("matches Windows 'Access is denied'", () => {
    expect(explainError("Access is denied. (os error 5)", "archive")).toContain("not allowed");
  });
  it("explains a full disk", () => {
    expect(explainError("copy: No space left on device (os error 28)", "archive")).toContain("disk is full");
  });
  it("suggests scanning again when the OS reports a vanished file", () => {
    expect(explainError("No such file or directory (os error 2)", "scan")).toContain("Scan again");
    expect(explainError("The system cannot find the path specified. (os error 3)", "preview")).toContain("Scan again");
  });
  it("passes the backend's own 'File no longer exists.' sentence through unchanged", () => {
    expect(explainError("File no longer exists.", "preview")).toBe("File no longer exists. Nothing was moved.");
  });
  it("explains a failed copy check without blaming the user", () => {
    expect(explainError("copy verification failed; original left untouched", "archive")).toContain("kept the original");
  });
  it("explains read-only locations", () => {
    expect(explainError("Read-only file system (os error 30)", "archive")).toContain("read-only");
  });
});

describe("explainError: rule order", () => {
  it("reads 'no such batch' as a missing History entry, not as a missing user file", () => {
    const out = explainError("no such batch: No such file or directory (os error 2)", "undo");
    expect(out).toContain("History entry could not be found");
    expect(out).not.toContain("moved or removed outside NEXUS");
  });
  it("explains an invalid batch id the same way", () => {
    expect(explainError("invalid batch id", "undo")).toContain("History entry could not be found");
  });
  it("blames outside changes only when undo is missing a real file", () => {
    expect(explainError("archived copy is missing", "undo")).toContain("missing");
  });
});

describe("explainError: what is safe afterwards", () => {
  const raw = "something unexpected";
  it("scan and preview say nothing changed / nothing moved", () => {
    expect(explainError(raw, "scan")).toContain("Nothing was changed");
    expect(explainError(raw, "preview")).toContain("Nothing was moved");
  });
  it("undo says unrestored files are safe in the archive", () => {
    expect(explainError(raw, "undo")).toContain("still safe in the archive");
  });
  it("archive never claims nothing moved, because a batch can fail part-way", () => {
    const inputs = [raw, "copy: Permission denied (os error 13)", "", "Nothing valid to move."];
    for (const i of inputs) {
      const out = explainError(i, "archive");
      expect(out).not.toMatch(/nothing was moved/i);
    }
    expect(explainError(raw, "archive")).toContain("may already have moved");
  });
});

describe("explainError: plain and unknown messages", () => {
  it("passes through sentences already written for people, adding the safety line", () => {
    expect(explainError("Choose at least one folder to scan.", "scan")).toBe(
      "Choose at least one folder to scan. Nothing was changed.");
  });
  it("adds a period to a plain sentence that has none", () => {
    expect(explainError("Not a folder: /x", "scan")).toBe("Not a folder: /x. Nothing was changed.");
  });
  it("keeps the original text of unknown errors under 'Details'", () => {
    expect(explainError("weird thing 0xDEAD", "preview")).toContain("Details: weird thing 0xDEAD");
  });
  it("strips a leading 'Error:' and accepts Error objects", () => {
    expect(explainError(new Error("Error: boom"), "scan")).toContain("Details: boom");
  });
  it("copes with an empty error and shows no empty 'Details'", () => {
    const out = explainError("", "undo");
    expect(out).toContain("still safe in the archive");
    expect(out).not.toContain("Details:");
  });
  it("gives every action a non-empty, sentence-like answer for anything thrown", () => {
    const actions: Action[] = ["scan", "preview", "archive", "undo"];
    for (const a of actions) {
      for (const e of [undefined, null, 42, {}, "x"]) {
        const out = explainError(e, a);
        expect(out.length).toBeGreaterThan(10);
      }
    }
  });
});
