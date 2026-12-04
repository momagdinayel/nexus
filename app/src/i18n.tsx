import { createElement, Fragment, useSyncExternalStore, type ReactNode } from "react";
import { AR } from "./lang/ar";

// Two languages: English (the source text itself is the key) and Arabic (right-to-left).
//
//   t("Scan")                                   -> "Scan" / "فحص"
//   t("Scanned {n} files", { n: 5 })            -> placeholders in braces
//   tp("{n} file|{n} files", n)                 -> English forms, singular first; Arabic has up to six
//   <T k="Compares the <b>content</b>" />       -> a little inline bold / code, parsed from the TEMPLATE
//
// A string with no Arabic entry shows in English instead of breaking, and a test fails the build
// when the code contains a string the Arabic catalogue does not have.

export type Lang = "en" | "ar";
export type PluralForms = Partial<Record<"zero" | "one" | "two" | "few" | "many" | "other", string>>;
export type Catalogue = Record<string, string | PluralForms>;

const KEY = "nexus.lang";
let current: Lang = "en";
const listeners = new Set<() => void>();
let catalogue: Catalogue = AR;

export const LANG_NAMES: Record<Lang, string> = { en: "English", ar: "العربية" };
export const isRtl = (l: Lang) => l === "ar";

/** The language to start in: a saved choice wins, then the system language, then English. Pure. */
export function detectLang(saved: string | null | undefined, system: string | readonly string[] | null | undefined): Lang {
  if (saved === "en" || saved === "ar") return saved;
  const list = typeof system === "string" ? [system] : Array.isArray(system) ? system : [];
  for (const s of list) {
    const base = String(s).toLowerCase().split("-")[0];
    if (base === "ar") return "ar";
    if (base === "en") return "en";
  }
  return "en";
}

export function getLang(): Lang { return current; }

/** Switch language: remembered, applied to <html lang dir>, and every component re-draws. */
export function setLang(l: Lang): void {
  if (l !== "en" && l !== "ar") return;
  current = l;
  try { localStorage.setItem(KEY, l); } catch { /* private mode: not remembered */ }
  applyToDocument(l);
  listeners.forEach((f) => f());
}

export function applyToDocument(l: Lang): void {
  if (typeof document === "undefined") return;
  document.documentElement.setAttribute("lang", l);
  document.documentElement.setAttribute("dir", isRtl(l) ? "rtl" : "ltr");
}

/** Read the saved/system language once at start-up (before the first paint). */
export function initLang(): Lang {
  let saved: string | null = null;
  try { saved = localStorage.getItem(KEY); } catch { /* ignore */ }
  const sys = typeof navigator !== "undefined" ? (navigator.languages?.length ? navigator.languages : navigator.language) : null;
  current = detectLang(saved, sys);
  applyToDocument(current);
  return current;
}

/** Test hook: use another catalogue (or the real one again). */
export function __useCatalogue(c: Catalogue | null): void { catalogue = c ?? AR; }

export function useLang(): Lang {
  return useSyncExternalStore(
    (cb) => { listeners.add(cb); return () => { listeners.delete(cb); }; },
    () => current,
    () => "en" as Lang,
  );
}

/** Number written for the current language. Latin digits in both: paths, sizes and dates in this
 *  app are Latin, and mixing digit systems in one line is harder to read than either. */
export function num(n: number): string {
  if (!Number.isFinite(n)) return String(n);
  try { return n.toLocaleString(current === "ar" ? "ar-u-nu-latn" : undefined); } catch { return String(n); }
}

function fill(s: string, vars?: Record<string, string | number>): string {
  if (!vars) return s;
  // One pass over the template, so a value that itself contains "{x}" is never expanded again.
  return s.replace(/\{([A-Za-z_][A-Za-z0-9_]*)\}/g, (m, k: string) => (Object.prototype.hasOwnProperty.call(vars, k) ? (typeof vars[k] === "number" ? num(vars[k] as number) : String(vars[k])) : m));
}

function lookup(key: string): string | PluralForms | undefined {
  if (current !== "ar") return undefined;
  return Object.prototype.hasOwnProperty.call(catalogue, key) ? catalogue[key] : undefined;
}

/** Translate `key` (the English text) and fill `{placeholders}`. */
export function t(key: string, vars?: Record<string, string | number>): string {
  const v = lookup(key);
  return fill(typeof v === "string" ? v : key, vars);
}

/** Choose the right plural form for `n`. `key` holds the English forms, `one|other`. */
export function tp(key: string, n: number, vars?: Record<string, string | number>): string {
  const all = { n, ...(vars ?? {}) };
  const v = lookup(key);
  if (v && typeof v === "object") {
    let cat: string = "other";
    try { cat = new Intl.PluralRules("ar").select(n); } catch { /* use "other" */ }
    const form = v[cat as keyof PluralForms] ?? v.other ?? v.one;
    if (typeof form === "string") return fill(form, all);
  }
  const [one, other] = key.split("|");
  return fill(n === 1 || !other ? one : other, all);
}

const RICH = /<(b|code|i)>([\s\S]*?)<\/\1>/g;

/** Split a translated template into text and the few tags it may contain. Tags come from the
 *  template only; values filled into it are plain text, so a file called "<b>x</b>" stays literal. */
export function richParts(template: string, vars?: Record<string, string | number>): { tag: "b" | "code" | "i" | null; text: string }[] {
  const out: { tag: "b" | "code" | "i" | null; text: string }[] = [];
  let last = 0;
  for (const m of template.matchAll(RICH)) {
    if (m.index! > last) out.push({ tag: null, text: fill(template.slice(last, m.index), vars) });
    out.push({ tag: m[1] as "b" | "code" | "i", text: fill(m[2], vars) });
    last = m.index! + m[0].length;
  }
  if (last < template.length) out.push({ tag: null, text: fill(template.slice(last), vars) });
  return out;
}

/** Like `t`, for text with a little bold or code in it. */
export function T({ k, vars }: { k: string; vars?: Record<string, string | number> }): ReactNode {
  const v = lookup(k);
  const template = typeof v === "string" ? v : k;
  return createElement(Fragment, null, ...richParts(template, vars).map((p, i) => (p.tag === null ? p.text : createElement(p.tag === "code" ? "code" : p.tag === "i" ? "i" : "strong", { key: i, className: p.tag === "code" ? "mono" : undefined }, p.text))));
}
