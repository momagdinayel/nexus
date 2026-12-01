import { describe, expect, it } from "vitest";
import { choiceLabel, nextChoice, parseChoice, readChoice, resolveTheme, saveChoice, THEME_KEY } from "./theme";

describe("theme choice", () => {
  it("accepts the three known values and treats anything else as system", () => {
    for (const v of ["system", "light", "dark"]) expect(parseChoice(v)).toBe(v);
    for (const v of [null, undefined, "", "Dark", "auto", 1, {}, "light "]) expect(parseChoice(v)).toBe("system");
  });

  it("an explicit choice ignores the OS; system follows it", () => {
    expect(resolveTheme("light", true)).toBe("light");
    expect(resolveTheme("dark", false)).toBe("dark");
    expect(resolveTheme("system", true)).toBe("dark");
    expect(resolveTheme("system", false)).toBe("light");
  });

  it("cycles system -> light -> dark -> system", () => {
    expect(nextChoice("system")).toBe("light");
    expect(nextChoice("light")).toBe("dark");
    expect(nextChoice("dark")).toBe("system");
  });

  it("labels are human words", () => {
    expect(choiceLabel("system")).toBe("Match system");
    expect(choiceLabel("light")).toBe("Light");
    expect(choiceLabel("dark")).toBe("Dark");
  });
});

describe("theme storage", () => {
  const fake = () => {
    const m = new Map<string, string>();
    return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), m };
  };

  it("round-trips a saved choice", () => {
    const s = fake();
    saveChoice(s, "dark");
    expect(s.m.get(THEME_KEY)).toBe("dark");
    expect(readChoice(s)).toBe("dark");
  });

  it("falls back to system when nothing or garbage is stored", () => {
    expect(readChoice(fake())).toBe("system");
    const s = fake();
    s.m.set(THEME_KEY, "purple");
    expect(readChoice(s)).toBe("system");
  });

  it("never throws when storage is missing or broken", () => {
    const broken = { getItem: () => { throw new Error("denied"); }, setItem: () => { throw new Error("full"); } };
    expect(readChoice(broken)).toBe("system");
    expect(() => saveChoice(broken, "dark")).not.toThrow();
    expect(readChoice(undefined)).toBe("system");
    expect(() => saveChoice(undefined, "light")).not.toThrow();
  });
});
