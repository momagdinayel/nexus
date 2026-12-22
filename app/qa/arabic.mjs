// Draws every screen of the BUILT interface in Arabic (right-to-left) and in English, with a mocked backend,
// and checks what a person would notice: page direction, mirrored layout, nothing cut off or overflowing,
// Latin paths staying in order, no English left on screen, no console errors.
// Run with:  node app/qa/arabic.mjs   (needs `npm run build` first, and Playwright)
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
for (const lang of ["ar", "en"]) for (const [w, h] of [[800, 520], [1100, 760], [1920, 1080]]) for (const zoom of [1, 2]) {
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, locale: lang === "ar" ? "ar-EG" : "en-US" });
  const page = await ctx.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e.message || e).slice(0, 160)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text().slice(0, 160)); });
  await page.addInitScript(({ answers, report, lang }) => {
    localStorage.setItem("nexus.lang", lang);
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
    window.__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } }, transformCallback: (cb) => { const id = Math.floor(Math.random() * 1e9); window["_" + id] = cb; return id; }, unregisterCallback: () => {},
      invoke: async (cmd) => (cmd === "scan" ? report : cmd in answers ? answers[cmd] : null) };
  }, { answers, report, lang });
  await page.route("http://nexus.test/**", async (route) => { let p = new URL(route.request().url()).pathname; if (p === "/") p = "/index.html";
    try { await route.fulfill({ body: await readFile(path.join(dist, p)), contentType: types[path.extname(p)] || "application/octet-stream" }); } catch { await route.fulfill({ status: 404, body: "" }); } });
  page.setDefaultTimeout(3000);
  await page.goto("http://nexus.test/"); await page.waitForSelector(".home");
  if (zoom !== 1) await page.evaluate((z) => { document.documentElement.style.zoom = String(z); }, zoom);
  const tag = `${lang} ${w}x${h} x${zoom}`;
  const dir = await page.evaluate(() => ({ lang: document.documentElement.lang, dir: document.documentElement.dir }));
  checks++; if (dir.lang !== lang || dir.dir !== (lang === "ar" ? "rtl" : "ltr")) problems.push({ tag, wrongDirection: dir });
  await page.click(".panel .row button:first-child"); await page.click("button.primary"); await page.waitForSelector(".tabs .tab");
  for (const [en, ar, btn] of TABS) {
    const name = lang === "ar" ? ar : en;
    await clickTab(page, `.tabs .tab:has-text("${name}")`).catch(() => problems.push({ tag, tab: en, couldNotOpen: true }));
    if (btn) await page.click(`button:has-text("${lang === "ar" ? btn[1] : btn[0]}")`).catch(() => {});
    if (en === "Find archived") { await page.fill('input[type="text"], input:not([type])', "budget").catch(() => {}); await page.keyboard.press("Enter").catch(() => {}); }
    await page.waitForTimeout(50);
    const r = await page.evaluate((isAr) => {
      const out = { overflowX: document.documentElement.scrollWidth - document.documentElement.clientWidth, clipped: [], english: [], scrambled: [] };
      for (const el of document.querySelectorAll("button, a, input, select, label")) {
        const b = el.getBoundingClientRect(); if (b.width === 0 || b.height === 0) continue;
        const cs = getComputedStyle(el);
        if (el.scrollWidth > el.clientWidth + 2 && cs.overflow === "visible" && !el.matches(".path, .mono, .pname, .pdir, .tm-box")) out.clipped.push((el.textContent || el.getAttribute("aria-label") || el.tagName).trim().slice(0, 40));
      }
      if (isAr) {
        // Latin sentences left on screen (words of 4+ Latin letters that are not a known name or a path/command)
        const KNOWN = /^(NEXUS|Git|HEAD|HEIC|RAW|Gradle|Maven|Rust|Python|Node|Postman|Time|Machine|Mac|macOS|Windows|Ctrl|Cmd|Enter|Esc|status|nexus|ignore|node_modules|npm|USB|Finder|Explorer|VS|Code|IntelliJ|DS_Store|Thumbs|Documents|Downloads|Users|Volumes|Backup|Movies|Reports|budget|final|Budget|report|notes|IMG|backup|shop|engine|origin|main|very|long|project|name|xlsx|docx|pdf|txt|zip|png|jpg|iso|json|env|file|files|label|PDFs|Rules|Old|installers|Installers|Work|app|abc|example|https|empty|zero|dead|gone|away|Code|Pictures|NEXUS_Archive|Archive|Q3|Reports)$/i;
        const walker = document.createTreeWalker(document.querySelector("#root"), NodeFilter.SHOW_TEXT);
        while (walker.nextNode()) {
          const n = walker.currentNode; const el = n.parentElement; if (!el || el.closest(".mono, .path, code, kbd, .pname, .pdir, pre, [lang=en], input, textarea, .tm-name") ) continue;
          for (const wd of (n.textContent.match(/[A-Za-z][A-Za-z']{3,}/g) || [])) if (!KNOWN.test(wd) && !/^(.)\1+$/.test(wd)) out.english.push(wd);
        }
      }
      return out;
    }, lang === "ar");
    checks++;
    if (r.overflowX > 1) problems.push({ tag, tab: en, horizontalOverflowPx: r.overflowX });
    if (r.clipped.length) problems.push({ tag, tab: en, clippedText: r.clipped.slice(0, 4) });
    if (r.english.length) problems.push({ tag, tab: en, englishLeftOnScreen: [...new Set(r.english)].slice(0, 6) });
    if (SHOTS && zoom === 1 && w === 1100) await page.screenshot({ path: `${SHOTS}/${lang}-${en.replace(/\W+/g, "_")}.png` });
  }
  // A Latin path inside an Arabic sentence must keep its own order: ~ then / then NEXUS_Archive, left to right.
  await clickTab(page, `.tabs .tab:has-text("${lang === "ar" ? "النسخ المكررة الفعلية" : "True duplicates"}")`).catch(() => {});
  const order = await page.evaluate(() => {
    const w = document.createTreeWalker(document.querySelector(".summary-p") || document.body, NodeFilter.SHOW_TEXT);
    let n; while ((n = w.nextNode())) { const i = n.textContent.indexOf("~/NEXUS_Archive"); if (i < 0) continue;
      const x = (k) => { const r = document.createRange(); r.setStart(n, i + k); r.setEnd(n, i + k + 1); return r.getBoundingClientRect().left; };
      return x(0) < x(2) && x(2) < x(14); }
    return null;
  });
  checks++; if (order === false) problems.push({ tag, pathOrderScrambled: true });
  if (errors.length) problems.push({ tag, consoleErrors: [...new Set(errors)].slice(0, 4) });
  await ctx.close();
}
await browser.close();
console.log(JSON.stringify({ checks, problems }, null, 1));
process.exit(problems.length ? 1 : 0);
