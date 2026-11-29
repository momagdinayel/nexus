import { describe, expect, it } from "vitest";
import { shortenDir, splitPath } from "./pathParts";

describe("splitPath", () => {
  it("splits a Unix path", () => {
    expect(splitPath("~/Downloads/a/report (1).pdf")).toEqual({ name: "report (1).pdf", dir: "~/Downloads/a" });
  });
  it("splits a Windows path", () => {
    expect(splitPath("C:\\Users\\me\\x.txt")).toEqual({ name: "x.txt", dir: "C:\\Users\\me" });
  });
  it("keeps the root for a file directly under it", () => {
    expect(splitPath("/file")).toEqual({ name: "file", dir: "/" });
  });
  it("handles a bare name", () => {
    expect(splitPath("plain")).toEqual({ name: "plain", dir: "" });
  });
  it("keeps emoji and non-Latin names intact", () => {
    expect(splitPath("~/dir/ñ 文件 🙂.txt")).toEqual({ name: "ñ 文件 🙂.txt", dir: "~/dir" });
  });
});

describe("shortenDir", () => {
  it("leaves a short folder alone", () => {
    expect(shortenDir("~/short/path")).toBe("~/short/path");
  });
  it("drops the middle, keeping the root and the nearest parents", () => {
    const out = shortenDir("/Users/me/Documents/Projects/client-work/2024/invoices/archive/old/backup-copy", 40);
    expect(out.startsWith("/Users/…/")).toBe(true);
    expect(out.endsWith("/backup-copy")).toBe(true);
    expect(out).not.toContain("client-work");
  });
  it("stays near the budget", () => {
    const out = shortenDir("/Users/me/Documents/Projects/client-work/2024/invoices/archive/old/backup-copy", 40);
    expect(out.length).toBeLessThanOrEqual(44);
  });
  it("does not mangle a folder with very few segments", () => {
    expect(shortenDir("/a/b", 1)).toBe("/a/b");
  });
  it("uses a backslash joiner for Windows paths", () => {
    expect(shortenDir("C:\\Users\\me\\Documents\\Projects\\client\\deep\\er\\still\\here", 30)).toContain("\\…\\");
  });
  it("keeps one huge segment whole (CSS wraps it, we never cut it)", () => {
    const huge = "/x/" + "y".repeat(100);
    expect(shortenDir(huge, 40)).toBe(huge);
  });
  it("always keeps the last folder, the one that tells copies apart", () => {
    const out = shortenDir("/a/bbbbbbbbbb/cccccccccc/dddddddddd/eeeeeeeeee/ffffffffff/last", 25);
    expect(out.endsWith("/last")).toBe(true);
  });
});
