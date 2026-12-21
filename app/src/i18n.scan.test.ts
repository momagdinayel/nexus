// Guards the translation: every sentence a person reads must go through t() / tp() / <T>, and every
// such sentence must have an Arabic entry. A new English string with no Arabic entry fails the build.
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { AR } from "./lang/ar";

// fileURLToPath, not .pathname: on Windows the pathname of a file URL is "/D:/a/..." and breaks.
const SRC = fileURLToPath(new URL(".", import.meta.url));
const files = (ext: RegExp) => readdirSync(SRC).filter((f) => ext.test(f) && !/\.test\./.test(f) && f !== "i18n.tsx" && f !== "main.tsx");
const read = (f: string) => readFileSync(join(SRC, f), "utf8");

/** Every string literal handed to t(...), tp(...), <T k="..."/>, in source order. */
export function usedKeys(code: string): string[] {
  const out: string[] = [];
  const re = /(?<![A-Za-z_])(?:t|tp|N_)\(\s*("(?:[^"\\]|\\.)*"|`(?:[^`\\]|\\.)*`)|<T\s+k=("(?:[^"\\]|\\.)*"|\{`(?:[^`\\]|\\.)*`\})/g;
  for (const m of code.matchAll(re)) {
    let lit = m[1] ?? m[2];
    if (lit.startsWith("{`")) lit = lit.slice(1, -1);
    if (lit.startsWith("`") && lit.includes("${")) continue; // built at run time: its pieces are translated separately
    try { out.push(lit.startsWith("`") ? lit.slice(1, -1) : JSON.parse(lit)); } catch { /* an escape we cannot read: skipped */ }
  }
  return out;
}

/** English text sitting directly in JSX (between tags) that is NOT wrapped. */
export function bareJsxText(code: string): string[] {
  const bad: string[] = [];
  // Text inside a <T k="..."> template is translated; the scanner must not read it as bare text.
  code = code.replace(/<T\s+k=(?:"(?:[^"\\]|\\.)*"|\{`(?:[^`\\]|\\.)*`\})[^>]*\/>/g, "<T />");
  // And a comparison such as `a >= 0 && b <` is code, not text.
  code = code.replace(/[=!]=?\s*\d[^<>\n]*&&[^<>\n]*/g, "");
  for (const m of code.matchAll(/(?<![=-])>([^<>{}\n]*[A-Za-z]{3,}[^<>{}\n]*)</g)) {
    const text = m[1].trim();
    if (!text || /^[\d\s.,:;·×…()/|+\-–—%]+$/.test(text)) continue;
    // The product name and other names that are the same in every language (an editor's own name).
    if (/^(?:&[a-z]+;|[A-Z]{1,3}|kbd|mono|NEXUS|VS Code|IntelliJ)$/.test(text)) continue;
    bad.push(text);
  }
  return bad;
}

describe("the translation covers everything", () => {
  const keys = new Set<string>();
  for (const f of files(/\.(tsx|ts)$/)) for (const k of usedKeys(read(f))) keys.add(k);

  it("finds a healthy number of strings (the scanner itself works)", () => {
    expect(keys.size).toBeGreaterThan(150);
  });

  it("every string in the code has an Arabic entry", () => {
    const missing = [...keys].filter((k) => !Object.prototype.hasOwnProperty.call(AR, k));
    expect(missing, `${missing.length} string(s) have no Arabic entry:\n${missing.join("\n")}`).toEqual([]);
  });

  it("no Arabic entry is left over for a string that is no longer in the code", () => {
    const stale = Object.keys(AR).filter((k) => !keys.has(k));
    expect(stale, `stale entries:\n${stale.join("\n")}`).toEqual([]);
  });

  it("every Arabic entry fills the same placeholders as its English text", () => {
    const ph = (s: string) => [...s.matchAll(/\{([A-Za-z_][A-Za-z0-9_]*)\}/g)].map((m) => m[1]).sort().join(",");
    const bad: string[] = [];
    for (const [k, v] of Object.entries(AR)) {
      const forms = typeof v === "string" ? [v] : Object.values(v);
      const want = ph(k.split("|").join(" "));
      const wantSet = new Set(want.split(",").filter(Boolean));
      for (const f of forms) {
        const got = new Set(ph(f).split(",").filter(Boolean));
        // every placeholder the Arabic uses must exist in English, and plain strings must use all of them
        for (const g of got) if (!wantSet.has(g)) bad.push(`${k} -> uses {${g}} which the English does not have`);
        if (typeof v === "string") for (const w of wantSet) if (!got.has(w)) bad.push(`${k} -> drops {${w}}`);
      }
    }
    expect(bad).toEqual([]);
  });

  it("every Arabic entry keeps the same inline tags as its English text", () => {
    const tags = (s: string) => [...s.matchAll(/<\/?(b|code|i)>/g)].map((m) => m[0]).sort().join("");
    const bad = Object.entries(AR).filter(([k, v]) => typeof v === "string" && tags(k) !== tags(v)).map(([k]) => k);
    expect(bad).toEqual([]);
  });

  it("plural entries have the forms Arabic needs", () => {
    const bad = Object.entries(AR).filter(([, v]) => typeof v === "object").filter(([, v]) => {
      const o = v as Record<string, string>;
      return !(o.one && o.two && o.few && o.many && o.other);
    }).map(([k]) => k);
    expect(bad).toEqual([]);
  });

  it("no Arabic entry is empty or left in English", () => {
    // Names that are written the same way in every language: the product, the tools and file formats
    // it talks about, and the keys on the keyboard. Anything else in Latin letters is untranslated text.
    const NAMES = /\b(?:NEXUS|Git|git|HEAD|HEIC|RAW|Gradle|Maven|Rust|Python|Node|Postman|Time Machine|Machine|Time|Mac|macOS|Windows|Ctrl|Cmd|Enter|Esc|Tab|CSV|status|nexus|ignore|nexus-ignore|node_modules|\.git|\.DS_Store|Thumbs\.db|DS_Store|Thumbs|db|modules|node|npm|USB|MB|VS Code|IntelliJ|VPN|AWS|GitHub|Slack|Google|API|JSON|web|auth|json|protected|PDF|Word|Excel|PowerPoint|Apidog|Downloads|dmg|pkg|exe|msi|rules|min_size_mb|older_than_days|name_contains|extensions|watch|move_to|pdf)\b/g;
    const bad: string[] = [];
    for (const [k, v] of Object.entries(AR)) {
      const forms = typeof v === "string" ? [v] : Object.values(v);
      for (const f of forms) {
        const plain = f.replace(/<[^>]+>|\{[^}]+\}/g, "").replace(NAMES, "");
        if (!f.trim()) bad.push(`${k} -> empty`);
        else if (/[A-Za-z]{3,}/.test(plain)) bad.push(`${k} -> still has English: ${plain.match(/[A-Za-z]{3,}/g)!.slice(0, 4).join(" ")}`);
      }
    }
    expect(bad).toEqual([]);
  });
});

describe("no English is left outside t()", () => {
  for (const f of files(/\.tsx$/)) {
    it(`${f} has no bare English text between tags`, () => {
      expect(bareJsxText(read(f)), `${f}: wrap these in t() or <T>`).toEqual([]);
    });
  }
});
