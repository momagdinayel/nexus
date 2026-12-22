// The simpler first screen, in the BUILT interface (mocked backend), English and Arabic:
// the "What you can clean" card, the five main tabs, and "More tools".
// Run with:  node app/qa/easy.mjs   (needs `npm run build` first, and Playwright)
import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_CORE || "/Users/mohamednayel/Desktop/book-store-tests/node_modules/playwright-core");
const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "dist");
const G = 1024 ** 3, MB = 1024 ** 2;
const grp = (n, wasted, noise = false) => ({ hash: "h" + n, size: wasted, paths: [`/Users/me/a${n}`, `/Users/me/b${n}`], wasted_bytes: wasted, noise });
const mkReport = (groups) => ({
  files_scanned: 50, walk_ms: 1, hash_ms: 1, skipped: [], roots: ["/Users/me"],
  duplicates: { groups, files_considered: 0, partial_hashed: 0, full_hashed: 0, unreadable: [] }, duplicate_folders: [], similar: [],
  secret_name_warnings: [], projects: [], repeated_projects: [],
  changes: { since: 0, new_large: [], gone_large: 0, grown: [], files_delta: 0, bytes_delta: 0, wasted_delta: 0 },
  biggest_folders: [], disk: { total: 500 * G, free: 400 * G, level: "ok" },
});
const OLD = { files: [{ path: "/Users/me/old.iso", size: 2 * G, mtime: 1, age_days: 900 }], total: 1, total_bytes: 2 * G, unknown_age: 0 };
const base = {
  app_info: { version: "0.5.4", commit: "abc1234", os: "macos", home: "/Users/me", archive_dir: "~/NEXUS_Archive" }, pick_folders: ["/Users/me"],
  archive_batches: [], home_summary: { archive: { batches: 0, files_in_archive: 0, bytes_in_archive: 0, last_batch_at: null, last_label: null }, archive_dir: "/a", pending_files: 0, pending_bytes: 0, watching: 0, problems: [] },
  monitor_status: { pending: 0, pending_bytes: 0, watching: [], problems: [], checks: 1 }, pins_get: [], recent: [], scheduled_result_take: null, profiles_get: [], packs_list: [],
  rules_get: { rules: [], error: null }, settings_get: { secret_scan_enabled: false, weekly_summary_enabled: false, last_summary_week: null, update_channel: "beta" },
  archive_overview_get: [], whats_new_get: { version: "1", show: false }, protected_get: [], portable_status: null, autostart_get: false, scan_history: [], "plugin:event|listen": 1, "plugin:event|unlisten": null, file_times: [],
  old_files_find: OLD,
};
const TX = {
  en: { head: "What you can clean", free: "You could free up to 3.0 GB", dup: "1.0 GB in duplicate copies", old: "2.0 GB in big files", none: "Nothing obvious to clean", startNoFolder: "Start here", startFolder: "Press Scan", more: "More tools", fewer: "Fewer tools", dupTab: "True duplicates", rules: "Rules" },
  ar: { head: "ما يمكنك تنظيفه", free: "3.0 GB", dup: "في نسخ مكررة", old: "في ملفات كبيرة", none: "لا شيء واضح يحتاج تنظيفًا", startNoFolder: "ابدأ من هنا", startFolder: "اضغط «فحص»", more: "مزيد من الأدوات", fewer: "أدوات أقل", dupTab: "النسخ المكررة الفعلية", rules: "القواعد" },
};
const browser = await chromium.launch();
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const problems = []; let checks = 0;
const ok = (c, what, extra) => { checks++; if (!c) problems.push({ what, ...(extra === undefined ? {} : { extra }) }); };
async function open(lang, extra = {}, withFolder = false) {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 800 }, locale: lang === "ar" ? "ar-EG" : "en-US" });
  const page = await ctx.newPage(); const errors = [];
  page.on("pageerror", (e) => errors.push(String(e.message || e).slice(0, 200)));
  await page.addInitScript(({ base, lang, extra, withFolder }) => {
    if (!sessionStorage.getItem("nx")) { sessionStorage.setItem("nx", "1"); localStorage.setItem("nexus.lang", lang); }
    window.__calls = []; window.__handlers = {};
    const all = { ...base, ...extra };
    window.__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } }, transformCallback: (cb) => { const id = Math.floor(Math.random() * 1e9); window["_" + id] = cb; return id; }, unregisterCallback: () => {}, convertFileSrc: (x) => x,
      invoke: async (cmd, args) => { window.__calls.push({ cmd, args }); if (cmd === "plugin:event|listen") { (window.__handlers[args.event] ||= []).push(args.handler); return 1; }
        const a = all[cmd]; if (a && a.__throw) throw a.__throw; return cmd in all ? a : null; } };
  }, { base, lang, extra, withFolder });
  await page.route("http://nexus.test/**", async (route) => { let p = new URL(route.request().url()).pathname; if (p === "/") p = "/index.html";
    try { await route.fulfill({ body: await readFile(path.join(dist, p)), contentType: types[path.extname(p)] || "application/octet-stream" }); } catch { await route.fulfill({ status: 404, body: "" }); } });
  page.setDefaultTimeout(3000);
  await page.goto("http://nexus.test/"); await page.waitForSelector(".home");
  return { ctx, page, errors };
}
const card = (page) => page.locator(".clean-card").innerText();
const scan = async (page) => { await page.click(".panel .row button:first-child"); await page.click("button.primary"); await page.waitForSelector(".clean-card ul, .clean-card p:not(.muted)"); await page.waitForTimeout(150); };

for (const lang of ["en", "ar"]) {
  const L = TX[lang], tag = (s) => `${lang}: ${s}`;
  { // before any folder or scan
    const { ctx, page, errors } = await open(lang);
    const c = await card(page);
    ok(c.includes(L.head) && c.includes(L.startNoFolder), tag("first screen tells a new person what to do"), c);
    ok((await page.locator(".tabs .tab").count()) <= 6, tag("only a few tabs before a scan"), await page.locator(".tabs .tab").allInnerTexts());
    ok(errors.length === 0, tag("no errors on start"), errors); await ctx.close();
  }
  { // scan with duplicates + old files
    const { ctx, page, errors } = await open(lang, { scan: mkReport([grp(1, 1 * G), grp(2, 5 * MB, true)]) });
    await scan(page);
    const c = await card(page);
    ok(c.includes(L.free), tag("shows the total"), c);
    ok(c.includes(L.dup) && c.includes(L.old), tag("shows both rows with sizes"), c);
    ok((await page.locator(".clean-rows li").count()) === 2, tag("two rows"));
    ok(!c.includes("5.0 MB"), tag("noise groups are not counted"), c);
    const main = (await page.locator(".tabs:not(.more-tabs) .tab").allInnerTexts()).map((s) => s.replace(/\s*\d+$/, "").trim());
    ok(main.length === 6, tag("five tabs plus the More button"), main);
    ok(!main.some((m) => /Rules|القواعد|Git|Disk|Pictures/.test(m)), tag("advanced tools are hidden by default"), main);
    await page.locator(".clean-rows li button").first().click();
    ok((await page.locator(".tabs .tab.active").first().innerText()).includes(L.dupTab), tag("Review opens the duplicates"));
    await page.locator(".more-btn").click();
    ok((await page.locator(".more-tabs .tab").count()) >= 8, tag("More tools shows the rest"));
    ok((await page.locator(".more-btn").getAttribute("aria-expanded")) === "true", tag("button says it is expanded"));
    await page.locator(".more-tabs .tab", { hasText: L.rules }).first().click();
    ok((await page.locator(".more-tabs").count()) === 1, tag("stays open while you are inside a tool from it"));
    ok((await page.locator(".more-btn").isDisabled()), tag("cannot be closed while inside one of its tools (you would lose your place)"));
    ok(errors.length === 0, tag("no page errors"), errors); await ctx.close();
  }
  { // nothing to clean
    const { ctx, page } = await open(lang, { scan: mkReport([]), old_files_find: { files: [], total: 0, total_bytes: 0, unknown_age: 0 } });
    await scan(page);
    ok((await card(page)).includes(L.none), tag("says plainly when there is nothing"), await card(page));
    ok((await page.locator(".clean-rows").count()) === 0, tag("no empty list"));
    await ctx.close();
  }
  { // hostile replies: old-files fails, or returns garbage
    for (const [name, v] of [["throws", { __throw: "boom" }], ["garbage", "xx"], ["nulls", { files: [null, 3, { path: 7 }], total: "a" }]]) {
      const { ctx, page, errors } = await open(lang, { scan: mkReport([grp(1, G)]), old_files_find: v });
      await scan(page);
      const c = await card(page);
      ok(c.includes("1.0 GB") && !/NaN|undefined|null/.test(c), tag(`old-files ${name}: duplicates still shown, nothing broken`), c);
      ok(errors.length === 0, tag(`old-files ${name}: no page errors`), errors); await ctx.close();
    }
    const { ctx, page, errors } = await open(lang, { scan: mkReport([{ hash: "x", size: 1, paths: [], wasted_bytes: NaN, noise: false }, grp(3, -5)]), old_files_find: { files: [], total: 0, total_bytes: 0, unknown_age: 0 } });
    await scan(page);
    ok(!/NaN|undefined/.test(await card(page)) && errors.length === 0, tag("bad numbers in groups never reach the screen"), errors); await ctx.close();
  }
  { // keyboard: More button is reachable and works with Enter
    const { ctx, page } = await open(lang, { scan: mkReport([grp(1, G)]) });
    await scan(page);
    await page.locator(".more-btn").focus(); await page.keyboard.press("Enter");
    ok((await page.locator(".more-tabs").count()) === 1, tag("More tools opens from the keyboard"));
    await page.keyboard.press("Enter");
    ok((await page.locator(".more-tabs").count()) === 0, tag("and closes again"));
    await ctx.close();
  }
}
await browser.close();
console.log(JSON.stringify({ checks, problems }, null, 1));
process.exit(problems.length ? 1 : 0);
