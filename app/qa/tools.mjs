// Behaviour check of the newest tools in the BUILT interface (mocked backend), in English and Arabic:
// old big files, almost-the-same names, the archive check, protected folders, trying a rule, the settings
// file, the text-size button, and what happens when the backend answers with garbage.
// Run with:  node app/qa/tools.mjs   (needs `npm run build` first, and Playwright)
import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_CORE || "/Users/mohamednayel/Desktop/book-store-tests/node_modules/playwright-core");
const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "dist");
const now = Math.floor(Date.now() / 1000), D = 86400, G = 1024 ** 3;
const report = {
  files_scanned: 50, walk_ms: 1, hash_ms: 1, skipped: [], roots: ["/Users/me"], protected_left_out: 4,
  duplicates: { groups: [], files_considered: 0, partial_hashed: 0, full_hashed: 0, unreadable: [] }, duplicate_folders: [],
  similar: [
    { kind: "NearName", base: "quarterly_report", paths: ["/Users/me/quarterly_report.docx", "/Users/me/quarterly_reprot.docx"] },
    { kind: "VersionedName", base: "budget", paths: ["/Users/me/budget.xlsx", "/Users/me/budget_v2.xlsx"] },
  ],
  secret_name_warnings: [], projects: [], repeated_projects: [],
  changes: { since: 0, new_large: [], gone_large: 0, grown: [], files_delta: 0, bytes_delta: 0, wasted_delta: 0 },
  biggest_folders: [], disk: { total: 500 * G, free: 400 * G, level: "ok" },
};
const OLD = { files: [{ path: "/Users/me/Movies/old.iso", size: 2 * G, mtime: now - 900 * D, age_days: 900 }, { path: "/Users/me/Movies/older.zip", size: G, mtime: now - 400 * D, age_days: 400 }], total: 2, total_bytes: 3 * G, unknown_age: 1 };
const CHECK_OK = { files: 3, ok: 3, missing: [], changed: [], unreadable: [], newly_fingerprinted: 3, rule_batches_skipped: 1, fingerprints_reset: 0, truncated: false };
const CHECK_BAD = { files: 3, ok: 1, missing: [{ path: "/arch/a.txt", batch_id: "b1", detail: "the archived file is gone" }], changed: [{ path: "/arch/b.txt", batch_id: "b1", detail: "its size is 9 bytes now, it was 5 when archived" }], unreadable: [], newly_fingerprinted: 0, rule_batches_skipped: 0, fingerprints_reset: 0, truncated: false };
const PLAN = { batch_id: "t", moves: [{ rule: "PDFs", from: "/Users/me/Downloads/a.pdf", to: "/Users/me/Docs/a.pdf", size: 5 }], skipped: [{ path: "/Users/me/Downloads/p.pdf", reason: "PDFs: it is inside a protected folder, so it was left alone" }], rule_errors: [], total_bytes: 5 };
const base = {
  app_info: { version: "0.5.3", commit: "abc1234", os: "macos", home: "/Users/me", archive_dir: "~/NEXUS_Archive" }, pick_folders: ["/Users/me"],
  archive_batches: [], home_summary: { archive: { batches: 0, files_in_archive: 0, bytes_in_archive: 0, last_batch_at: null, last_label: null }, archive_dir: "/a", pending_files: 0, pending_bytes: 0, watching: 0, problems: [] },
  monitor_status: { pending: 0, pending_bytes: 0, watching: [], problems: [], checks: 1 }, pins_get: [], recent: [], scheduled_result_take: null, profiles_get: [], packs_list: [],
  rules_get: { rules: [{ name: "PDFs", enabled: false, watch: "~/Downloads", extensions: ["pdf"], name_contains: [], older_than_days: null, min_size_mb: null, move_to: "~/Docs" }], error: null },
  settings_get: { secret_scan_enabled: false, weekly_summary_enabled: false, last_summary_week: null, update_channel: "beta" }, archive_overview_get: [],
  whats_new_get: { version: "1", show: false }, protected_get: [{ path: "/Users/me/Taxes", exists: true }, { path: "/Volumes/Gone", exists: false }], old_files_find: OLD, archive_check_run: CHECK_OK,
  rule_try: PLAN, portable_status: null, autostart_get: false, scan_history: [], "plugin:event|listen": 1, "plugin:event|unlisten": null, file_times: [],
};
const TX = {
  en: { oldTab: "Old big files", protect: "Leave these folders alone", checkArch: "Check the archive", tryIt: "Try it", near: "almost the same name", copies: "versions / copies", file: "Save settings to a file…", load: "Load settings from a file…", left: "left out of this scan", clean: "All 3 archived files are there and unchanged.", problems: "2 problems", sizeNormal: "Text size: normal", sizeLarge: "Text size: large" },
  ar: { oldTab: "ملفات كبيرة قديمة", protect: "اترك هذه المجلدات", checkArch: "فحص الأرشيف", tryIt: "جرّبها", near: "اسم يكاد يكون مطابقًا", copies: "إصدارات / نسخ", file: "حفظ الإعدادات في ملف…", load: "تحميل الإعدادات من ملف…", left: "استُبعد", clean: "كل الملفات المؤرشفة وعددها", problems: "مشكلتان", sizeNormal: "حجم النص", sizeLarge: "كبير" },
};
const browser = await chromium.launch();
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const problems = [];
let checks = 0;
const ok = (cond, what, extra) => { checks++; if (!cond) problems.push({ what, ...(extra === undefined ? {} : { extra }) }); };

async function open(lang, extra = {}, setup = null) {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 800 }, locale: lang === "ar" ? "ar-EG" : "en-US" });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e.message || e).slice(0, 200)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text().slice(0, 200)); });
  await page.addInitScript(({ base, report, lang, extra, setup }) => {
    if (!sessionStorage.getItem("nx-init")) { sessionStorage.setItem("nx-init", "1"); localStorage.setItem("nexus.lang", lang); if (setup) for (const [k, v] of Object.entries(setup)) localStorage.setItem(k, v); }
    window.__calls = []; window.__handlers = {};
    const all = { ...base, ...extra };
    window.__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } }, transformCallback: (cb) => { const id = Math.floor(Math.random() * 1e9); window["_" + id] = cb; return id; }, unregisterCallback: () => {}, convertFileSrc: (x) => x,
      invoke: async (cmd, args) => {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") { (window.__handlers[args.event] ||= []).push(args.handler); return 1; }
        const a = all[cmd];
        if (a && a.__throw) throw a.__throw;
        return cmd === "scan" ? report : cmd in all ? a : null;
      } };
  }, { base, report, lang, extra, setup });
  await page.route("http://nexus.test/**", async (route) => { let p = new URL(route.request().url()).pathname; if (p === "/") p = "/index.html";
    try { await route.fulfill({ body: await readFile(path.join(dist, p)), contentType: types[path.extname(p)] || "application/octet-stream" }); } catch { await route.fulfill({ status: 404, body: "" }); } });
  page.setDefaultTimeout(3000);
  await page.goto("http://nexus.test/"); await page.waitForSelector(".home");
  return { ctx, page, errors };
}
const calls = (page, cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const text = (page, sel) => page.locator(sel).first().innerText().catch(() => "");
async function scanIt(page) { await page.click(".panel .row button:first-child"); await page.click("button.primary"); await page.waitForSelector(".tabs .tab"); }
async function clickMore(page, name) {
  if (!(await tab(page, name).count())) await page.locator(".more-btn:not([disabled])").click({ timeout: 500 }).catch(() => {});
  await tab(page, name).click();
}
const tab = (page, name) => page.locator(".tabs .tab").filter({ hasText: new RegExp("^\\s*" + name + "\\s*\\d*\\s*$") }).first();

for (const lang of ["en", "ar"]) {
  const L = TX[lang], tag = (s) => `${lang}: ${s}`;

  // ---- after a scan: protected note, near names, old big files
  {
    const { ctx, page, errors } = await open(lang);
    await scanIt(page);
    ok((await text(page, "main, body")).includes(L.left) || (await page.locator("p[role=status]").allInnerTexts()).join(" ").includes(L.left), tag("a note says files in protected folders were left out"));
    await clickMore(page, lang === "en" ? "Similar names" : "أسماء متشابهة");
    await page.waitForSelector(".card");
    const tags = (await page.locator(".card .tag").allInnerTexts()).join("|");
    ok(tags.includes(L.near) && tags.includes(L.copies), tag("near names and versions are told apart"), tags);
    const boxes = await page.locator(".card input[type=checkbox]").count();
    ok(boxes >= 4, tag("near-name files can be ticked for archiving"), boxes);
    ok((await page.locator(".card .linklike").count()) >= 2, tag("both kinds can be compared"));

    await clickMore(page, L.oldTab);
    await page.waitForSelector(".row-item");
    ok((await calls(page, "old_files_find")).length >= 1, tag("old files are asked for on opening"));
    ok((await page.locator(".row-item").count()) === 2, tag("both old files are listed"));
    const body = await text(page, "main");
    ok(/900|2/.test(body) && body.includes("old.iso"), tag("size and name are shown"), body.slice(0, 200));
    await page.locator(".row-item input").first().check();
    ok((await page.locator("main .linklike", { hasText: /1/ }).count()) >= 1, tag("ticking offers to preview archiving"));
    const c = (await calls(page, "old_files_find")).at(-1);
    ok(c.args.minMb === 100 && c.args.minDays === 365, tag("defaults are 100 MB and 365 days"), c.args);
    await page.fill("input[type=number] >> nth=0", "-5"); await page.fill("input[type=number] >> nth=1", "99999999999999");
    await page.locator("main button.primary").click();
    const c2 = (await calls(page, "old_files_find")).at(-1);
    ok(c2.args.minMb === 0 && c2.args.minDays === 100000, tag("silly numbers are clamped before they are sent"), c2.args);
    ok(errors.length === 0, tag("no page errors on the scan tabs"), errors);
    await ctx.close();
  }

  // ---- archive check
  {
    const { ctx, page, errors } = await open(lang);
    await clickMore(page, lang === "en" ? "Archive" : "الأرشيف");
    await page.waitForSelector(".check-box");
    ok(!(await calls(page, "archive_check_run")).length, tag("the archive is never read until you press the button"));
    await page.locator(".check-box button").first().click();
    await page.waitForSelector(".check-box [role=status]");
    ok((await text(page, ".check-box [role=status]")).includes(L.clean), tag("a clean check says so"), await text(page, ".check-box [role=status]"));
    await ctx.close();
    const bad = await open(lang, { archive_check_run: CHECK_BAD });
    await clickMore(bad.page, lang === "en" ? "Archive" : "الأرشيف");
    await bad.page.locator(".check-box button").first().click();
    await bad.page.waitForSelector(".check-box [role=status]");
    const t2 = await text(bad.page, ".check-box [role=status]");
    ok(t2.includes(L.problems) && t2.includes("a.txt") && t2.includes("b.txt"), tag("problems are counted and named"), t2);
    ok(!/repaired by|fixed/.test(t2), tag("never claims to have repaired anything"));
    await bad.ctx.close();
    const garbage = await open(lang, { archive_check_run: { files: "x", missing: [null, 4, { path: 9 }], changed: "no", ok: NaN } });
    await clickMore(garbage.page, lang === "en" ? "Archive" : "الأرشيف");
    await garbage.page.locator(".check-box button").first().click();
    await garbage.page.waitForSelector(".check-box [role=status]");
    ok(garbage.errors.length === 0, tag("a garbage reply does not crash the page"), garbage.errors);
    ok(!/NaN|undefined|null/.test(await text(garbage.page, ".check-box")), tag("no NaN or undefined on screen"));
    await garbage.ctx.close();
    const failing = await open(lang, { archive_check_run: { __throw: "Another check is still running. Wait for it to finish." } });
    await clickMore(failing.page, lang === "en" ? "Archive" : "الأرشيف");
    await failing.page.locator(".check-box button").first().click();
    await failing.page.waitForSelector(".check-box .warn");
    ok((await text(failing.page, ".check-box .warn")).length > 5, tag("a refused check shows a readable message"));
    await failing.ctx.close();
  }

  // ---- rules page: try a rule, protected folders, settings file
  {
    const { ctx, page, errors } = await open(lang);
    await clickMore(page, lang === "en" ? "Rules" : "القواعد");
    await page.waitForSelector(".protected-box");
    ok((await text(page, ".protected-box")).includes(L.protect), tag("protected folders box is on the Rules page"));
    ok((await page.locator(".protected-box li").count()) === 2, tag("both protected folders are listed"));
    ok((await text(page, ".protected-box")).length > 20 && (await page.locator(".protected-box .tag").count()) === 1, tag("a folder that is gone is marked"));
    await page.locator(".protected-box li button").first().click();
    const rm = (await calls(page, "protected_remove")).at(-1);
    ok(rm && rm.args.path === "/Users/me/Taxes", tag("remove sends only the listed path"), rm);
    await page.locator(".protected-box > button, .protected-box .linklike").last().click();
    ok((await calls(page, "protected_add_pick")).length === 1, tag("adding opens the folder picker in the backend"));

    await page.locator(".card .card-h button", { hasText: L.tryIt }).first().click();
    await page.waitForSelector("[role=region]");
    const trial = await text(page, "[role=region]");
    ok(trial.includes("a.pdf") && trial.includes("p.pdf"), tag("trial shows what would move and what was skipped"), trial.slice(0, 200));
    const tc = (await calls(page, "rule_try")).at(-1);
    ok(tc && tc.args.rule.name === "PDFs" && (await calls(page, "rules_apply")).length === 0 && (await calls(page, "rules_save")).length === 0, tag("a trial saves nothing and moves nothing"));

    await page.locator(".settings-file button", { hasText: L.file }).click();
    ok((await calls(page, "settings_export")).length === 1, tag("saving settings calls the backend"));
    await ctx.close();
    const imp = await open(lang, { settings_import: { path: null, report: { rules_added: 2, rules_skipped: 1, pins_added: 0, protected_added: 1, folders_missing: 3, channel_set: true } } });
    await clickMore(imp.page, lang === "en" ? "Rules" : "القواعد");
    await imp.page.locator(".settings-file button", { hasText: L.load }).click();
    await imp.page.waitForSelector(".settings-file .ok");
    const line = await text(imp.page, ".settings-file .ok");
    ok(line.length > 30 && !/NaN|undefined/.test(line), tag("loading shows what was added"), line);
    await imp.ctx.close();
    const cancel = await open(lang, { settings_import: { path: null, report: null } });
    await clickMore(cancel.page, lang === "en" ? "Rules" : "القواعد");
    await cancel.page.locator(".settings-file button", { hasText: L.load }).click();
    await cancel.page.waitForTimeout(150);
    ok((await cancel.page.locator(".settings-file .ok, .settings-file .warn").count()) === 0, tag("cancelling the file window shows nothing"));
    await cancel.ctx.close();
    const bad = await open(lang, { settings_import: { __throw: "That is not a NEXUS settings file." } });
    await clickMore(bad.page, lang === "en" ? "Rules" : "القواعد");
    await bad.page.locator(".settings-file button", { hasText: L.load }).click();
    await bad.page.waitForSelector(".settings-file .warn");
    ok((await text(bad.page, ".settings-file .warn")).length > 10, tag("a bad file shows a readable message"));
    await bad.ctx.close();
    const port = await open(lang, { portable_status: "/Volumes/Stick/nexus-data" });
    await clickMore(port.page, lang === "en" ? "Rules" : "القواعد");
    await port.page.waitForSelector(".settings-file code");
    ok((await text(port.page, ".settings-file code")).includes("nexus-data"), tag("portable mode shows where the data is"));
    await port.ctx.close();
    ok(errors.length === 0, tag("no page errors on the Rules page"), errors);
  }

  // ---- text size
  {
    const { ctx, page, errors } = await open(lang);
    const html = () => page.evaluate(() => document.documentElement.getAttribute("data-size"));
    ok((await html()) === "normal", tag("starts at normal size"));
    ok((await text(page, ".size-btn")).includes(L.sizeNormal) && (lang === "en" ? true : (await text(page, ".size-btn")).includes("عادي")), tag("the button names the current size"), await text(page, ".size-btn"));
    await page.click(".size-btn");
    ok((await html()) === "large" && (await text(page, ".size-btn")).includes(L.sizeLarge), tag("one press makes it large"));
    await page.click(".size-btn"); await page.click(".size-btn");
    ok((await html()) === "normal", tag("three presses come back to normal"));
    await page.click(".size-btn");
    ok((await page.evaluate(() => localStorage.getItem("nexus.textsize"))) === "large", tag("the choice is remembered"));
    await ctx.close();
    const back = await open(lang, {}, { "nexus.textsize": "larger" });
    ok((await back.page.evaluate(() => document.documentElement.getAttribute("data-size"))) === "larger", tag("a saved size is applied on start"));
    await back.ctx.close();
    for (const junk of ["huge", "__proto__", "", "LARGE"]) {
      const j = await open(lang, {}, { "nexus.textsize": junk });
      ok((await j.page.evaluate(() => document.documentElement.getAttribute("data-size"))) === "normal", tag(`saved size ${JSON.stringify(junk)} falls back to normal`));
      await j.ctx.close();
    }
    // large text must not make the page wider than the window
    const wide = await open(lang, {}, { "nexus.textsize": "larger" });
    await scanIt(wide.page);
    const overflow = await wide.page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    ok(overflow <= 2, tag("the largest text does not make the page scroll sideways"), overflow);
    ok(errors.length === 0 && wide.errors.length === 0, tag("no page errors with large text"), wide.errors);
    await wide.ctx.close();
  }
}
await browser.close();
console.log(JSON.stringify({ checks, problems }, null, 1));
process.exit(problems.length ? 1 : 0);
