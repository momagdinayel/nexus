// Behaviour check of the newest features in the BUILT interface (mocked backend): What's new, the ? shortcuts list,
// folders dropped onto the window, the remembered tab, update offers (beta wording, never forced), the update
// channel choice, scan history and report export. English and Arabic.
// Run with:  node app/qa/extras.mjs   (needs `npm run build` first, and Playwright)   (needs `npm run build` first, and Playwright)
import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_CORE || "/Users/mohamednayel/Desktop/book-store-tests/node_modules/playwright-core");
const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "dist");
const SHOTS = process.env.SHOTS || "";
const now = Math.floor(Date.now() / 1000), D = 86400, G = 1024 ** 3;
const long = "very-long-project-name-" + "x".repeat(60);
const dupGroups = Array.from({ length: 4 }, (_, i) => ({ hash: "h" + i, size: 5e6 + i, wasted_bytes: 1e7, noise: false, paths: ["/Users/me/Documents/Reports/Q3-2025/budget_final_v" + i + ".xlsx", "/Users/me/Downloads/budget (" + i + ").xlsx"] }));
const report = {
  files_scanned: 12345, walk_ms: 80, hash_ms: 120, skipped: [{ path: "/Users/me/locked", reason: "permission denied" }], roots: ["/Users/me"],
  duplicates: { groups: dupGroups, files_considered: 9, partial_hashed: 1, full_hashed: 1, unreadable: [] },
  duplicate_folders: [{ a: "/Users/me/A", b: "/Users/me/B", similarity: 0.97, matched_files: 40, shared_bytes: 4e6, files_a: 41, files_b: 40 }],
  similar: [{ kind: "VersionedName", base: "report", paths: ["/Users/me/report.txt", "/Users/me/report_v2.txt"] }], secret_name_warnings: [{ path: "/Users/me/.env", reason: "environment file" }],
  projects: [{ name: long, path: "/Users/me/" + long, stack: ["Node"], has_git: true, branch: "main", detached: false, remote: "https://example.com/r.git", last_modified: now - 3 * D }],
  repeated_projects: [], changes: { since: now - D, new_large: [["/Users/me/big.iso", 6e8]], gone_large: 0, grown: [], files_delta: 12, bytes_delta: 1e9, wasted_delta: 2 * G },
  biggest_folders: [{ path: "/Users/me/Movies", bytes: 9 * G, files: 10 }], disk: { total: 500 * G, free: 5 * G, level: "critical" },
};
const map = {
  folder: "/Users/me", total_bytes: 9 * G, total_files: 1200, other_bytes: 0, other_count: 0, roots: ["/Users/me"],
  entries: [{ name: "Movies", path: "/Users/me/Movies", bytes: 5 * G, files: 40, is_folder: true }, { name: "Documents", path: "/Users/me/Documents", bytes: 3 * G, files: 900, is_folder: true }, { name: "backup.zip", path: "/Users/me/backup.zip", bytes: 1 * G, files: 1, is_folder: false }],
  boxes: [{ x: 0, y: 0, w: 55.6, h: 100 }, { x: 55.6, y: 0, w: 44.4, h: 75 }, { x: 55.6, y: 75, w: 44.4, h: 25 }],
};
const answers = {
  app_info: { version: "0.5.0", commit: "abc1234", os: "macos", home: "/Users/me", archive_dir: "~/NEXUS_Archive" }, pick_folders: ["/Users/me"], pick_folder: "/Volumes/Backup/Documents",
  archive_batches: [{ batch_id: "b", created_at: now - D, moves: [{ from: "/Users/me/a.txt", to: "/a/a.txt", size: 5 }], moved: [{ from: "/Users/me/a.txt", to: "/a/a.txt", size: 5 }], undone: false, label: "Rules: PDFs" }],
  home_summary: { archive: { batches: 3, files_in_archive: 41, bytes_in_archive: 7e8, last_batch_at: now - 2 * D, last_label: "Rules: x" }, archive_dir: "/a", pending_files: 7, pending_bytes: 1e7, watching: 2, problems: [] },
  monitor_status: { pending: 7, pending_bytes: 1e7, watching: ["/Users/me/Downloads"], problems: [], checks: 3 }, pins_get: [{ path: "/Users/me/Code", exists: true }],
  recent: [{ path: "/Users/me/Documents/notes.txt", size: 2e6, mtime: now - 3600, score: 1 }], scheduled_result_take: null,
  profiles_get: [{ name: "Work", folders: ["/Users/me"], schedule: "daily", last_scanned: now - 3 * D, missing: [] }], packs_list: [{ id: "installers", title: "Old installers", about: "Installers in Downloads.", rules: 2 }],
  rules_get: { rules: [{ name: "PDFs", enabled: true, watch: "~/Downloads", extensions: ["pdf"], name_contains: [], older_than_days: 30, min_size_mb: null, move_to: "~/Docs" }], error: null },
  settings_get: { secret_scan_enabled: true, weekly_summary_enabled: true, last_summary_week: 5 },
  hygiene: { items: [{ path: "/Users/me/Code/app", changed: 4, unpushed: 2, problem: null }], unusual: [] },
  backup_check_run: [{ path: "/Users/me/Code/app", name: "app", risk: "at_risk", reasons: ["Not under Git and not in a synced folder: no other copy was found."] }],
  images_find: { groups: [{ looks_identical: false, max_distance: 4, members: [{ path: "/Users/me/Pictures/IMG.png", size: 4e6, width: 4000, height: 3000, mtime: 1 }, { path: "/Users/me/s.jpg", size: 4e5, width: 800, height: 600, mtime: 1 }] }], images_checked: 40, images_unreadable: 2, images_unsupported: 5, images_flat: 1, truncated: false },
  archive_overview_get: [{ batch_id: "b", created_at: now - D, label: "Rules: PDFs", files: 41, bytes: 7e8, undone: false }],
  verify_folders: { original: "/o", copy: "/c", files_in_original: 1204, files_in_copy: 1199, same: 1196, identical: false, incomplete: false, truncated: false, missing: [{ path: "2025/Budget.xlsx", detail: "48213 bytes, not in the copy" }], different: [{ path: "reports/Q3.docx", detail: "original 8 bytes, copy 9 bytes" }], extra: [], unchecked: [], unreadable_folders: [] },
  archive_find: [{ batch_id: "1-ab", original: "/Users/me/Downloads/Budget 2025.xlsx", archived: "/Users/me/NEXUS_Archive/1-ab/Budget 2025.xlsx", size: 48213, archived_at: now - 12 * D, label: "Rules: Documents", missing: false }, { batch_id: "1-ab", original: "/Users/me/Downloads/old.xlsx", archived: "/x", size: 5, archived_at: now - 12 * D, label: null, missing: true }],
  rebuildable_find: { items: [{ path: "/Users/me/Code/shop/node_modules", kind: "node_modules", project: "/Users/me/Code/shop", bytes: 1.4 * G, files: 48210, size_is_lower_bound: false, project_last_touched: now - 300 * D, days_idle: 300, regenerate: "npm ci" }], total_bytes: 1.4 * G, unreadable_folders: [], age_unknown: 0, truncated: false },
  tidy_find: { items: [{ path: "/Users/me/Old/empty", kind: "empty_folder", note: "A folder with nothing in it.", modified: now - 90 * D, target: null }, { path: "/Users/me/zero.txt", kind: "zero_byte_file", note: "A file with nothing in it.", modified: now - 5 * D, target: null }, { path: "/Users/me/dead", kind: "broken_link", note: "A link whose target no longer exists.", modified: null, target: "/gone/away" }], empty_folders: 1, zero_byte_files: 1, broken_links: 1, unreadable_folders: [], truncated: false },
  disk_map_get: map, search: { files: [{ path: "/Users/me/Documents/notes.txt", size: 5, mtime: 1, score: 1 }], projects: [] }, update_check: { current: "0.5.0", latest: "v0.6.0", newer: true, page: "x", message: "A newer version is available: v0.6.0. You have 0.5.0." },
  "plugin:event|listen": 1, "plugin:event|unlisten": null, autostart_get: false, file_times: [], archive_preview: { batch_id: "b", moves: [{ from: "/Users/me/Downloads/budget (1).xlsx", to: "/A/b.xlsx", size: 5e6 }], rejected: [], total_bytes: 5e6 },
};
const TABS = [["Home", "الرئيسية", null], ["True duplicates", "النسخ المكررة الفعلية", null], ["Duplicate folders", "المجلدات المكررة", null], ["Similar names", "أسماء متشابهة", null], ["Projects", "المشاريع", null], ["Sensitive names", "أسماء حساسة", null],
  ["Git check", "فحص Git", ["Check all projects", "فحص كل المشاريع"]], ["Only here?", "هنا فقط؟", ["Check my projects", "فحص مشاريعي"]], ["Pictures", "الصور", ["Find look-alike pictures", "البحث عن صور متشابهة"]],
  ["Rebuildable", "قابلة لإعادة البناء", ["Find rebuildable folders", "البحث عن مجلدات قابلة لإعادة البناء"]], ["Tidy up", "ترتيب", ["Find things to tidy", "البحث عمّا يحتاج إلى ترتيب"]], ["Disk map", "خريطة القرص", null],
  ["Verify a copy", "التحقق من نسخة", ["Compare", "مقارنة"]], ["Find archived", "بحث في الأرشيف", null], ["Rules", "القواعد", null], ["Archive", "الأرشيف", null], ["History", "السجل", null]];



// Tabs under "More tools" are only on the page once that button is pressed.
async function clickTab(page, sel, opts) {
  if (!(await page.locator(sel).count())) await page.locator(".more-btn:not([disabled])").click({ timeout: 500 }).catch(() => {});
  return page.click(sel, opts);
}

const browser = await chromium.launch();
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const problems = [];
let checks = 0;
const ok = (cond, what, extra) => { checks++; if (!cond) problems.push({ what, ...(extra === undefined ? {} : { extra }) }); };
const HIST = [
  { taken_at: now - 100, files: 12, bytes: 3 * G, wasted: G, files_delta: 2, bytes_delta: G, wasted_delta: -G, archived_files: 3, archived_bytes: 2 * G },
  { taken_at: now - 5 * D, files: 10, bytes: 2 * G, wasted: 2 * G, files_delta: null, bytes_delta: null, wasted_delta: null, archived_files: 0, archived_bytes: 0 },
];

async function open(lang, extra = {}, setup = null) {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 760 }, locale: lang === "ar" ? "ar-EG" : "en-US" });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e.message || e).slice(0, 200)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text().slice(0, 200)); });
  await page.addInitScript(({ answers, report, lang, extra, setup }) => {
    if (!sessionStorage.getItem("nx-init")) { sessionStorage.setItem("nx-init", "1"); localStorage.setItem("nexus.lang", lang); if (setup) for (const [k, v] of Object.entries(setup)) localStorage.setItem(k, v); }
    window.__calls = []; window.__handlers = {};
    const all = { ...answers, ...extra };
    window.__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } }, transformCallback: (cb) => { const id = Math.floor(Math.random() * 1e9); window["_" + id] = cb; return id; }, unregisterCallback() {},
      invoke: async (cmd, args) => {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") { (window.__handlers[args.event] ||= []).push(args.handler); return 1; }
        const a = all[cmd];
        if (a && a.__throw) throw a.__throw;
        return cmd === "scan" ? report : cmd in all ? a : null;
      } };
    window.__emit = (event, payload) => { for (const h of window.__handlers[event] || []) window["_" + h]({ event, id: 1, payload }); };
  }, { answers, report, lang, extra, setup });
  await page.route("http://nexus.test/**", async (route) => { let p = new URL(route.request().url()).pathname; if (p === "/") p = "/index.html";
    try { await route.fulfill({ body: await readFile(path.join(dist, p)), contentType: types[path.extname(p)] || "application/octet-stream" }); } catch { await route.fulfill({ status: 404, body: "" }); } });
  page.setDefaultTimeout(3000);
  await page.goto("http://nexus.test/"); await page.waitForSelector(".home, .tabs .tab.active");
  return { ctx, page, errors };
}
const calls = (page, cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c), cmd);
const visible = (page, sel) => page.locator(sel).first().isVisible().catch(() => false);
async function scanIt(page) { await page.click(".panel .row button:first-child"); await page.click("button.primary"); await page.waitForSelector(".tabs .tab"); }
const TX = {
  en: { whatsNew: "What's new in", keys: "Keyboard shortcuts", got: "Got it", drop: "Drop a folder here to add it", testVersion: "test version", upToYou: "up to you", install: "Install update", history: "History", scanHistory: "Scan history", saveReport: "Save a report", stable: "Stable releases only", rules: "Rules", close: "Close", check: "Check for updates" },
  ar: { whatsNew: "الجديد في", keys: "اختصارات لوحة المفاتيح", got: "حسنًا", drop: "أفلت مجلدًا هنا لإضافته", testVersion: "نسخة اختبار", upToYou: "قرارك", install: "تثبيت التحديث", history: "السجل", scanHistory: "سجل الفحوصات", saveReport: "حفظ تقرير", stable: "الإصدارات المستقرة فقط", rules: "القواعد", close: "إغلاق", check: "التحقق من التحديثات" },
};

for (const lang of ["en", "ar"]) {
  const L = TX[lang], tag = (s) => `${lang}: ${s}`;

  // ---- What's new: shown once, closes on Esc and on the button, and is remembered
  {
    const { ctx, page, errors } = await open(lang, { whats_new_get: { version: "0.9.9", show: true } });
    await page.waitForSelector(".modal");
    ok((await page.locator(".modal h2").innerText()).includes(L.whatsNew) && (await page.locator(".modal h2").innerText()).includes("0.9.9"), tag("what's new title"));
    ok((await page.locator(".modal li").count()) >= 5, tag("what's new lists the changes"));
    ok((await page.evaluate(() => document.activeElement?.className || "")).includes("primary"), tag("focus moves to the button"));
    await page.keyboard.press("Escape");
    ok(!(await visible(page, ".modal")), tag("Esc closes what's new"));
    ok((await calls(page, "whats_new_seen")).length === 1, tag("closing marks it seen"));
    ok(errors.length === 0, tag("no console errors (what's new)"), errors);
    await ctx.close();
  }
  {
    const { ctx, page } = await open(lang, { whats_new_get: { version: "0.9.9", show: false } });
    await page.waitForTimeout(150);
    ok(!(await visible(page, ".modal")), tag("no note when already seen"));
    ok((await calls(page, "whats_new_seen")).length === 0, tag("nothing recorded when not shown"));
    await ctx.close();
  }
  {
    // a hostile reply must neither crash nor show the note
    for (const bad of [null, "yes", { show: "true" }, { version: 5, show: true }, { __throw: "boom" }]) {
      const { ctx, page, errors } = await open(lang, { whats_new_get: bad });
      await page.waitForTimeout(120);
      ok(!(await visible(page, ".modal")) && errors.length === 0, tag("hostile whats_new reply"), { bad, errors });
      await ctx.close();
    }
  }

  // ---- ? opens the shortcuts, Esc closes, and typing ? in a field does not
  {
    const { ctx, page } = await open(lang);
    await page.keyboard.press("?");
    await page.waitForSelector(".modal");
    ok((await page.locator(".modal h2").innerText()) === L.keys, tag("shortcuts title"));
    ok((await page.locator(".shortcuts > div").count()) >= 4, tag("shortcuts rows"));
    await page.keyboard.press("Escape");
    ok(!(await visible(page, ".modal")), tag("Esc closes shortcuts"));
    await scanIt(page);
    await page.focus("input.search");
    await page.keyboard.type("what?");
    ok(!(await visible(page, ".modal")), tag("? typed in a field does not open the list"));
    ok((await page.inputValue("input.search")) === "what?", tag("the ? reaches the field"));
    await page.keyboard.press("Control+k");
    ok(await visible(page, ".qs"), tag("Ctrl+K still opens search"));
    await page.waitForFunction(() => document.activeElement?.classList.contains("qs-input"));
    await page.keyboard.press("Escape");
    await page.waitForSelector(".qs", { state: "detached" });
    await page.click(".about .keys-link");
    ok(await visible(page, ".modal"), tag("footer link opens the list"));
    await ctx.close();
  }

  // ---- folders dropped onto the window
  {
    const { ctx, page, errors } = await open(lang, { whats_new_get: { version: "1", show: false } });
    await page.evaluate(() => window.__emit("nexus:drag", true));
    await page.waitForSelector(".dropframe");
    ok((await page.locator(".dropframe").innerText()).includes(L.drop), tag("drop frame text"));
    await page.evaluate(() => window.__emit("nexus:drag", false));
    ok(!(await visible(page, ".dropframe")), tag("drop frame goes away"));
    await page.evaluate(() => window.__emit("nexus:dropped", { folders: ["/Users/me/A", "/Users/me/B", "/Users/me/A"], ignored: 2 }));
    await page.waitForSelector(".chips li");
    ok((await page.locator(".chips li").count()) === 2, tag("dropped folders become chips, once each"));
    ok((await page.locator(".ok").first().innerText()).length > 5, tag("a message says what happened"));
    ok(/\b2\b|٢|مجلدان/.test(await page.locator(".ok").first().innerText()), tag("the notice counts the folders added (2)"));
    await page.evaluate(() => window.__emit("nexus:dropped", { folders: ["/Users/me/A"], ignored: 0 }));
    ok((await page.locator(".chips li").count()) === 2, tag("dropping the same folder again adds nothing"));
    await page.evaluate(() => window.__emit("nexus:dropped", { folders: Array.from({ length: 300 }, (_, i) => "/d/" + i), ignored: 0 }));
    ok((await page.locator(".chips li").count()) === 200, tag("the list stops at its limit"), await page.locator(".chips li").count());
    for (const bad of [null, {}, { folders: "x" }, { folders: [1, null, {}] }, { folders: null, ignored: "a" }]) await page.evaluate((b) => window.__emit("nexus:dropped", b), bad);
    ok((await page.locator(".chips li").count()) === 200 && errors.length === 0, tag("hostile drop payloads change nothing"), errors);
    ok((await calls(page, "scan")).length === 0, tag("a drop never starts a scan"));
    await ctx.close();
  }

  // ---- the tab is remembered; nonsense falls back to Home
  {
    const { ctx, page } = await open(lang, { whats_new_get: { version: "1", show: false } });
    await clickTab(page, `.tabs .tab:has-text("${L.rules}")`);
    ok((await page.evaluate(() => localStorage.getItem("nexus.tab"))) === "rules", tag("tab saved"));
    await page.reload(); await page.waitForSelector(".tabs, .home");
    ok(await page.locator(".tabs .tab.active").first().innerText().then((s) => s.includes(L.rules)), tag("reopens on the saved tab"));
    await ctx.close();
    {
      const o = await open(lang, { whats_new_get: { version: "1", show: false }, archive_batches: [] }, { "nexus.tab": "history" });
      await o.page.waitForTimeout(300);
      ok((await calls(o.page, "archive_batches")).length >= 1, tag("a restored History tab loads its list"));
      await o.ctx.close();
    }
    for (const saved of ["dupes", "nope", "__proto__", "constructor", ""]) {
      const o = await open(lang, { whats_new_get: { version: "1", show: false } }, { "nexus.tab": saved });
      ok((await o.page.locator(".home").count()) === 1, tag(`saved tab ${JSON.stringify(saved)} falls back to Home`));
      await o.ctx.close();
    }
  }

  // ---- update offers: a beta is explained and never installed without a click
  {
    const beta = { current: "0.5.2", latest: "v0.6.0-beta.1", newer: true, is_beta: true, no_stable: false, page: "x", message: "m" };
    const { ctx, page } = await open(lang, { whats_new_get: { version: "1", show: false }, update_check: beta });
    ok((await calls(page, "update_check")).length === 0, tag("no update check on its own"));
    await page.click(`.about button:has-text("${L.check}")`);
    await page.waitForSelector(".update [role=status]");
    const txt = await page.locator(".update [role=status]").innerText();
    ok(txt.includes("v0.6.0-beta.1"), tag("shows the version"), txt);
    ok(lang === "ar" ? txt.includes(L.testVersion) && txt.includes(L.upToYou) : txt.toLowerCase().includes(L.testVersion) && txt.toLowerCase().includes(L.upToYou), tag("beta is explained as a test version and a choice"), txt);
    ok((await calls(page, "update_install")).length === 0, tag("nothing installs without a click"));
    await page.click(`.update button:has-text("${L.install}")`);
    const inst = await calls(page, "update_install");
    ok(inst.length === 1 && inst[0].args.version === "v0.6.0-beta.1", tag("install names the version the user was shown"), inst);
    await ctx.close();
  }
  {
    const stable = { current: "0.5.2", latest: "v0.6.0", newer: true, is_beta: false, no_stable: false, page: "x", message: "m" };
    const { ctx, page } = await open(lang, { whats_new_get: { version: "1", show: false }, update_check: stable });
    await page.click(`.about button:has-text("${L.check}")`);
    await page.waitForSelector(".update [role=status]");
    const txt = await page.locator(".update [role=status]").innerText();
    ok(!/beta|بيتا|تجريب/i.test(txt), tag("a final release is not called a beta"), txt);
    await ctx.close();
  }
  {
    const { ctx, page, errors } = await open(lang, { whats_new_get: { version: "1", show: false }, update_install: { __throw: "A scan is running. Wait for it to finish, then install the update." }, update_check: { current: "0.5.2", latest: "v0.6.0", newer: true, is_beta: false, no_stable: false, page: "x", message: "m" } });
    await page.click(`.about button:has-text("${L.check}")`);
    await page.click(`.update button:has-text("${L.install}")`);
    await page.waitForSelector(".update .warn");
    ok(await page.locator(`.update button:has-text("${L.install}")`).isEnabled(), tag("after a refused install the button works again"));
    ok(errors.length === 0, tag("refused install: no console errors"), errors);
    await ctx.close();
  }

  // ---- update channel choice (Rules tab > Settings)
  {
    const { ctx, page } = await open(lang, { whats_new_get: { version: "1", show: false }, settings_get: { secret_scan_enabled: false, weekly_summary_enabled: false, last_summary_week: null, update_channel: "beta" }, settings_set_update_channel: { secret_scan_enabled: false, weekly_summary_enabled: false, last_summary_week: null, update_channel: "stable" } });
    await clickTab(page, `.tabs .tab:has-text("${L.rules}")`);
    await page.waitForSelector(".channel");
    ok((await page.locator(".channel input:checked").count()) === 1, tag("exactly one channel is chosen"));
    await page.click(`.channel label:has-text("${L.stable}")`);
    const c = await calls(page, "settings_set_update_channel");
    ok(c.length === 1 && c[0].args.channel === "stable", tag("choosing stable is sent"), c);
    ok(await page.locator('.channel input[name="update-channel"]').first().isChecked(), tag("stable shows as chosen"));
    await ctx.close();
  }

  // ---- scan history and export (History tab, after a scan)
  {
    const { ctx, page, errors } = await open(lang, { whats_new_get: { version: "1", show: false }, scan_history: HIST, export_report: { path: "/Users/me/Documents/nexus-duplicates.csv", truncated: false } });
    await scanIt(page);
    await clickTab(page, `.tabs .tab:has-text("${L.history}")`);
    await page.waitForSelector(".history-box");
    ok((await page.locator(".history-box li").count()) === 2, tag("two scans listed"));
    const first = await page.locator(".history-box li").first().innerText();
    ok(first.includes("3.0 GB") || /3\.0/.test(first), tag("size shown"), first);
    ok(/[+−]/.test(first), tag("growth shown with a sign"), first);
    ok((await page.locator(".history-box li").nth(1).innerText()).length > 20, tag("first scan row has text"));
    ok(await visible(page, ".export-bar"), tag("export bar present"));
    ok((await page.locator(".export-bar button").count()) === 4, tag("four report buttons"));
    await page.locator(".export-bar button").first().click();
    await page.waitForSelector(".export-bar .ok");
    const e = await calls(page, "export_report");
    ok(e.length === 1 && e[0].args.kind === "duplicates", tag("the report kind is sent"), e);
    ok((await page.locator(".export-bar .ok").innerText()).includes("nexus-duplicates.csv"), tag("the saved path is shown"));
    ok(errors.length === 0, tag("history/export: no console errors"), errors);
    await ctx.close();
  }
  {
    // cancelled save window (null) shows nothing; a failure shows an alert and the buttons work again
    const { ctx, page } = await open(lang, { whats_new_get: { version: "1", show: false }, scan_history: [], export_report: null });
    await scanIt(page);
    await clickTab(page, `.tabs .tab:has-text("${L.history}")`);
    await page.waitForSelector(".export-bar");
    ok(await page.locator(".history-box .muted").count() >= 2, tag("empty history says so"));
    await page.locator(".export-bar button").nth(1).click();
    await page.waitForTimeout(100);
    ok((await page.locator(".export-bar .ok, .export-bar .warn").count()) === 0, tag("cancel shows no message"));
    ok(await page.locator(".export-bar button").first().isEnabled(), tag("buttons usable after cancel"));
    await ctx.close();
    const o = await open(lang, { whats_new_get: { version: "1", show: false }, scan_history: { __throw: "Scan some folders first." }, export_report: { __throw: "Could not save the report: disk full" } });
    await scanIt(o.page);
    await clickTab(o.page, `.tabs .tab:has-text("${L.history}")`);
    await o.page.waitForSelector(".export-bar");
    await o.page.locator(".export-bar button").first().click();
    await o.page.waitForSelector(".export-bar .warn");
    ok((await o.page.locator(".export-bar .warn").innerText()).length > 5, tag("an export error is shown"));
    ok(await o.page.locator(".export-bar button").first().isEnabled(), tag("buttons usable after an error"));
    await o.ctx.close();
    // hostile history rows must not crash
    const h = await open(lang, { whats_new_get: { version: "1", show: false }, scan_history: [null, 5, "x", { taken_at: "z" }, { taken_at: 1, files: NaN, bytes: Infinity, wasted: -5, files_delta: "a", bytes_delta: 1e300, wasted_delta: NaN, archived_files: -3, archived_bytes: "z" }] });
    await scanIt(h.page);
    await clickTab(h.page, `.tabs .tab:has-text("${L.history}")`);
    await h.page.waitForSelector(".history-box");
    const t = await h.page.locator(".history-box").innerText();
    ok(!/NaN|undefined|Infinity/.test(t) && h.errors.length === 0, tag("hostile history rows"), { t, e: h.errors });
    await h.ctx.close();
  }

  // ---- every new surface in this language: direction, nothing wider than the window, no English left in Arabic
  {
    const { ctx, page } = await open(lang, { whats_new_get: { version: "1", show: true }, scan_history: HIST });
    await page.waitForSelector(".modal");
    const w = await page.evaluate(() => ({ over: document.documentElement.scrollWidth - document.documentElement.clientWidth, dir: document.documentElement.dir, latin: [...document.querySelectorAll(".modal li, .modal h2, .modal p")].map((e) => e.textContent).join(" ").match(/[A-Za-z]{4,}/g) || [] }));
    ok(w.over <= 1, tag("what's new fits the window"), w);
    ok(lang === "en" || w.latin.every((x) => /^(NEXUS|History)$/.test(x)), tag("no English left in the Arabic note"), w.latin);
    await ctx.close();
  }
}
await browser.close();
console.log(JSON.stringify({ checks, problems }, null, 1));
process.exit(problems.length ? 1 : 0);
