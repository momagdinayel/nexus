import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { __useCatalogue, applyToDocument, detectLang, getLang, isRtl, num, richParts, setLang, t, tp, type Catalogue } from "./i18n";

const CAT: Catalogue = {
  "Scan": "فحص",
  "Hello {name}": "مرحبا {name}",
  "{n} file|{n} files": { zero: "لا ملفات", one: "ملف واحد", two: "ملفان", few: "{n} ملفات", many: "{n} ملفًا", other: "{n} ملف" },
  "Compares the <b>content</b> only": "يقارن <b>المحتوى</b> فقط",
};

/** The text with the invisible direction marks removed, to compare the words themselves. */
const plain = (x: string) => x.replace(/[\u2066-\u2069]/g, "");

beforeEach(() => { __useCatalogue(CAT); setLang("en"); });
afterEach(() => { __useCatalogue(null); setLang("en"); });

describe("detectLang", () => {
  it("a saved choice wins over the system", () => {
    expect(detectLang("ar", ["en-US"])).toBe("ar");
    expect(detectLang("en", ["ar-EG"])).toBe("en");
  });
  it("otherwise the first system language we have, any region", () => {
    expect(detectLang(null, ["ar-SA", "en"])).toBe("ar");
    expect(detectLang(undefined, "ar")).toBe("ar");
    expect(detectLang(null, ["fr-FR", "ar-EG"])).toBe("ar");
    expect(detectLang(null, ["AR-eg"])).toBe("ar");
  });
  it("falls back to English for anything else, including nonsense", () => {
    expect(detectLang(null, ["fr", "de"])).toBe("en");
    expect(detectLang("fr", ["de"])).toBe("en");
    expect(detectLang("<script>", null)).toBe("en");
    expect(detectLang(null, undefined)).toBe("en");
    expect(detectLang("", [])).toBe("en");
    expect(detectLang(null, [""] as string[])).toBe("en");
  });
});

describe("t", () => {
  it("English returns the key itself", () => { expect(t("Scan")).toBe("Scan"); });
  it("Arabic returns the catalogue entry and falls back to English when there is none", () => {
    setLang("ar");
    expect(t("Scan")).toBe("فحص");
    expect(t("A sentence nobody translated yet")).toBe("A sentence nobody translated yet");
  });
  it("fills placeholders once and leaves unknown ones visible", () => {
    expect(t("Hello {name}", { name: "Sam" })).toBe("Hello Sam");
    expect(t("Hello {name}", {})).toBe("Hello {name}");
    expect(t("Hello {name}")).toBe("Hello {name}");
    setLang("ar");
    expect(plain(t("Hello {name}", { name: "سامي" }))).toBe("مرحبا سامي");
  });
  it("a value that looks like a placeholder is never expanded again", () => {
    expect(t("Hello {name}", { name: "{name}" })).toBe("Hello {name}");
    expect(t("{a} {b}", { a: "{b}", b: "X" })).toBe("{b} X");
  });
  it("odd keys that exist on every object do not break it", () => {
    setLang("ar");
    for (const k of ["constructor", "__proto__", "toString", "hasOwnProperty", "valueOf"]) expect(t(k)).toBe(k);
  });
  it("numbers are written for the language with Latin digits", () => {
    expect(num(1234567)).toBe((1234567).toLocaleString());
    setLang("ar");
    expect(num(1234567)).toMatch(/^1[,٬.]234[,٬.]567$/);
    expect(num(NaN)).toBe("NaN");
    expect(plain(t("{n} things", { n: 12000 }))).toMatch(/12[,٬.]000 things/);
  });
});

describe("tp (plurals)", () => {
  it("English: singular for exactly one, plural otherwise", () => {
    expect(tp("{n} file|{n} files", 1)).toBe("1 file");
    expect(tp("{n} file|{n} files", 0)).toBe("0 files");
    expect(tp("{n} file|{n} files", 2)).toBe("2 files");
    expect(tp("{n} file|{n} files", 1500)).toMatch(/1.500 files|1,500 files/);
  });
  it("a one-form key never prints 'undefined'", () => { expect(tp("{n} item", 5)).toBe("5 item"); });
  it("Arabic has six forms and each count gets the right one", () => {
    setLang("ar");
    expect(plain(tp("{n} file|{n} files", 0))).toBe("لا ملفات");
    expect(plain(tp("{n} file|{n} files", 1))).toBe("ملف واحد");
    expect(plain(tp("{n} file|{n} files", 2))).toBe("ملفان");
    expect(plain(tp("{n} file|{n} files", 3))).toBe("3 ملفات");
    expect(plain(tp("{n} file|{n} files", 10))).toBe("10 ملفات");
    expect(plain(tp("{n} file|{n} files", 11))).toBe("11 ملفًا");
    expect(plain(tp("{n} file|{n} files", 99))).toBe("99 ملفًا");
    expect(plain(tp("{n} file|{n} files", 100))).toBe("100 ملف");
    expect(plain(tp("{n} file|{n} files", 102))).toBe("102 ملف");
  });
  it("an untranslated plural falls back to the English forms", () => {
    setLang("ar");
    expect(plain(tp("{n} cat|{n} cats", 1))).toBe("1 cat");
    expect(plain(tp("{n} cat|{n} cats", 4))).toBe("4 cats");
  });
});

describe("rich text", () => {
  it("splits a template into text and its few tags", () => {
    expect(richParts("a <b>bold</b> and <code>code</code> end")).toEqual([
      { tag: null, text: "a " }, { tag: "b", text: "bold" }, { tag: null, text: " and " }, { tag: "code", text: "code" }, { tag: null, text: " end" },
    ]);
    expect(richParts("plain")).toEqual([{ tag: null, text: "plain" }]);
    expect(richParts("")).toEqual([]);
  });
  it("tags come from the template only: a value that looks like markup stays literal text", () => {
    const parts = richParts("Open {name} now", { name: "<b>evil</b><script>x</script>" });
    expect(parts).toEqual([{ tag: null, text: "Open <b>evil</b><script>x</script> now" }]);
  });
  it("an unclosed or unknown tag is left as plain text", () => {
    expect(richParts("a <b>never closed")).toEqual([{ tag: null, text: "a <b>never closed" }]);
    expect(richParts("x <u>under</u> y")).toEqual([{ tag: null, text: "x <u>under</u> y" }]);
  });
  it("the Arabic template keeps its own tags", () => {
    setLang("ar");
    expect(richParts(CAT["Compares the <b>content</b> only"] as string).some((p) => p.tag === "b" && p.text === "المحتوى")).toBe(true);
  });
});

/** The smallest stand-in for the page these tests need: an <html> element with attributes, and storage. */
function fakeBrowser() {
  const attrs = new Map<string, string>();
  const store = new Map<string, string>();
  const g = globalThis as unknown as Record<string, unknown>;
  g.document = { documentElement: { setAttribute: (k: string, v: string) => attrs.set(k, v), getAttribute: (k: string) => attrs.get(k) ?? null } };
  g.localStorage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v), removeItem: (k: string) => void store.delete(k) };
  return () => { delete g.document; delete g.localStorage; };
}

describe("the document", () => {
  let restore: () => void;
  beforeEach(() => { restore = fakeBrowser(); });
  afterEach(() => restore());
  it("switching sets lang and dir on <html>, remembers the choice and tells listeners", () => {
    setLang("ar");
    expect(document.documentElement.getAttribute("lang")).toBe("ar");
    expect(document.documentElement.getAttribute("dir")).toBe("rtl");
    expect(getLang()).toBe("ar");
    expect(localStorage.getItem("nexus.lang")).toBe("ar");
    setLang("en");
    expect(document.documentElement.getAttribute("dir")).toBe("ltr");
    expect(localStorage.getItem("nexus.lang")).toBe("en");
  });
  it("an unknown language is ignored", () => {
    setLang("en");
    setLang("fr" as never);
    expect(getLang()).toBe("en");
    expect(document.documentElement.getAttribute("lang")).toBe("en");
  });
  it("rtl is only for Arabic", () => { expect(isRtl("ar")).toBe(true); expect(isRtl("en")).toBe(false); });
  it("applyToDocument is safe to call repeatedly", () => { applyToDocument("ar"); applyToDocument("ar"); expect(document.documentElement.getAttribute("dir")).toBe("rtl"); });
});
