import { describe, expect, it } from "vitest";
import { fileManagerName, osName, tildePath, versionLabel } from "./appInfo";

describe("tildePath", () => {
  it("shortens a macOS home folder", () => {
    expect(tildePath("/Users/mo/Downloads/a.pdf", "/Users/mo")).toBe("~/Downloads/a.pdf");
    expect(tildePath("/Users/mo", "/Users/mo")).toBe("~");
  });
  it("shortens a Windows home folder, keeping backslashes", () => {
    expect(tildePath("C:\\Users\\Mo\\Downloads\\a.pdf", "C:\\Users\\Mo")).toBe("~\\Downloads\\a.pdf");
    expect(tildePath("C:\\Users\\Mo", "C:\\Users\\Mo")).toBe("~");
  });
  it("treats Windows paths as case-insensitive and either slash as the same", () => {
    expect(tildePath("c:\\users\\mo\\Docs", "C:\\Users\\Mo")).toBe("~\\Docs");
    expect(tildePath("C:/Users/Mo/Docs", "C:\\Users\\Mo")).toBe("~\\Docs");
  });
  it("does not shorten a folder that merely starts with the same letters", () => {
    expect(tildePath("/Users/mohamed/x", "/Users/mo")).toBe("/Users/mohamed/x");
    expect(tildePath("C:\\Users\\Mohamed\\x", "C:\\Users\\Mo")).toBe("C:\\Users\\Mohamed\\x");
  });
  it("leaves paths outside home alone, and handles a trailing slash on home", () => {
    expect(tildePath("D:\\Data\\a", "C:\\Users\\Mo")).toBe("D:\\Data\\a");
    expect(tildePath("/Volumes/X/a", "/Users/mo/")).toBe("/Volumes/X/a");
    expect(tildePath("/Users/mo/a", "/Users/mo/")).toBe("~/a");
  });
  it("is case-sensitive on macOS and Linux", () => {
    expect(tildePath("/users/mo/a", "/Users/mo")).toBe("/users/mo/a");
  });
  it("falls back to the macOS rule before the backend has answered", () => {
    expect(tildePath("/Users/mo/a", "")).toBe("~/a");
    expect(tildePath("C:\\Users\\Mo\\a", "")).toBe("C:\\Users\\Mo\\a");
  });
  it("keeps non-Latin and emoji folder names", () => {
    expect(tildePath("C:\\Users\\Mo\\مستندات\\ملف 🎉.pdf", "C:\\Users\\Mo")).toBe("~\\مستندات\\ملف 🎉.pdf");
  });
});

describe("labels", () => {
  it("names the OS and file manager", () => {
    expect(osName("windows")).toBe("Windows");
    expect(osName("macos")).toBe("macOS");
    expect(osName("freebsd")).toBe("freebsd");
    expect(fileManagerName("windows")).toBe("File Explorer");
    expect(fileManagerName("macos")).toBe("Finder");
    expect(fileManagerName("linux")).toBe("your file manager");
  });
  it("shows the commit only when it is a real one", () => {
    expect(versionLabel({ version: "0.1.0", commit: "a5fe40b" })).toBe("v0.1.0 · a5fe40b");
    expect(versionLabel({ version: "0.1.0", commit: "dev" })).toBe("v0.1.0");
    expect(versionLabel({ version: "", commit: "" })).toBe("");
  });
});
