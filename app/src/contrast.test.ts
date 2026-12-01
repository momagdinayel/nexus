import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";

/**
 * Reads the real stylesheet and checks the WCAG contrast of every text/background pairing in
 * both themes, so a colour change that makes something unreadable fails the build.
 */

const css: string = readFileSync(new URL("./styles.css", import.meta.url), "utf8");

function tokens(block: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const m of block.matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{3,6})\s*;/g)) out[m[1]] = m[2];
  return out;
}
const between = (start: string, end: string) => {
  const a = css.indexOf(start);
  const b = css.indexOf(end, a + start.length);
  if (a < 0 || b < 0) throw new Error(`could not find ${start}`);
  return css.slice(a, b);
};

const light = tokens(between(":root {", ":root[data-theme=\"dark\"]"));
const dark = { ...light, ...tokens(between(":root[data-theme=\"dark\"] {", "@media (prefers-color-scheme: dark)")) };
const systemDark = { ...light, ...tokens(between("@media (prefers-color-scheme: dark)", ":root[data-theme=\"light\"]")) };

function lum(hex: string): number {
  let h = hex.slice(1);
  if (h.length === 3) h = [...h].map((c) => c + c).join("");
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16) / 255)
    .map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
const ratio = (a: string, b: string) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

// [foreground, background, minimum ratio]. 4.5 is body text; 3 is for non-text indicators.
const PAIRS: [string, string, number][] = [
  ["text", "bg", 4.5], ["text", "panel", 4.5],
  ["muted", "bg", 4.5], ["muted", "panel", 4.5], ["muted", "tag", 4.5],
  ["accent", "bg", 4.5], ["accent", "panel", 4.5], ["on-accent", "accent", 4.5],
  ["warn", "panel", 4.5], ["ok", "panel", 4.5], ["danger", "panel", 4.5], ["on-accent", "danger", 4.5],
  ["signal", "panel", 3], ["line", "panel", 1.1],
];

describe.each([["light", light], ["dark", dark], ["system-dark", systemDark]] as const)("%s theme", (_name, t) => {
  it.each(PAIRS)("%s on %s is at least %s:1", (fg, bg, min) => {
    expect(t[fg], `missing token --${fg}`).toBeDefined();
    expect(t[bg], `missing token --${bg}`).toBeDefined();
    expect(ratio(t[fg], t[bg])).toBeGreaterThanOrEqual(min);
  });
});

describe("theme definitions", () => {
  it("the OS-driven dark palette is identical to the explicit dark palette", () => {
    for (const k of Object.keys(dark)) expect(systemDark[k], `--${k}`).toBe(dark[k]);
  });
  it("defines every token in both palettes", () => {
    const names = ["bg", "panel", "text", "muted", "line", "accent", "on-accent", "warn", "ok", "danger", "tag", "signal"];
    for (const n of names) { expect(light[n], n).toBeDefined(); expect(dark[n], n).toBeDefined(); }
  });
  it("no colour is hard-coded outside the token blocks", () => {
    const rest = css.replace(/:root[^{]*\{[^}]*\}/g, "");
    const stray = [...rest.matchAll(/#[0-9a-fA-F]{3,8}\b/g)].map((m) => m[0])
      // swatches in the theme button show the two real backgrounds on purpose
      .filter((c) => !["#fff", "#14171f"].includes(c.toLowerCase()));
    expect(stray).toEqual([]);
  });
});
