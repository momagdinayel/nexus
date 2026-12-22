// Stress test: the built interface with a very large scan result (thousands of duplicate groups,
// projects, similar names, sensitive names). Measures time to show each tab, DOM size, JS heap and
// whether the page stays responsive. Mocked backend, no real files.
import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_CORE || "/Users/mohamednayel/Desktop/book-store-tests/node_modules/playwright-core");
const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "dist");
const now = Math.floor(Date.now() / 1000), D = 86400;
const GROUPS = Number(process.env.GROUPS || 5000), PROJECTS = Number(process.env.PROJECTS || 3000);
const dir = (i) => "/Users/me/Documents/area" + (i % 97) + "/sub" + (i % 13) + "/";
const report = {
  files_scanned: 1_250_000, walk_ms: 4000, hash_ms: 9000, skipped: Array.from({ length: 500 }, (_, i) => ({ path: "/x/locked" + i, reason: "permission denied" })), roots: ["/Users/me"],
  duplicates: {
    groups: [{ hash: "hbig", size: 10, wasted_bytes: 10 * 150000, noise: false, paths: Array.from({ length: 150000 }, (_, k) => "/Users/me/cache/" + k + ".tmp") }].concat(Array.from({ length: GROUPS }, (_, i) => ({ hash: "h" + i, size: 1000 + i, wasted_bytes: (1000 + i) * 2, noise: i % 50 === 0, paths: [0, 1, 2].map((k) => dir(i + k) + "file_" + i + "_copy" + k + ".dat") }))),
    files_considered: 900000, partial_hashed: 1000, full_hashed: 2000, unreadable: [],
  },
  duplicate_folders: Array.from({ length: 300 }, (_, i) => ({ a: "/Users/me/A" + i, b: "/Users/me/B" + i, shared_files: 40, shared_bytes: 4e6, a_only: [], b_only: [], coverage: 0.99 })),
  similar: Array.from({ length: 4000 }, (_, i) => ({ kind: "VersionedName", base: "report" + i, paths: [dir(i) + "report" + i + ".txt", dir(i) + "report" + i + "_v2.txt"] })),
  secret_name_warnings: Array.from({ length: 2000 }, (_, i) => ({ path: dir(i) + ".env" + i, reason: "environment file" })),
  projects: Array.from({ length: PROJECTS }, (_, i) => ({ name: "project-" + i, path: dir(i) + "project-" + i, stack: ["Node"], has_git: i % 2 === 0, branch: "main", detached: false, remote: null, last_modified: now - (i % 900) * D })),
  repeated_projects: [], changes: null, biggest_folders: [], disk: null,
};
const answers = {
  app_info: { version: "0.3.2", commit: "abc1234", os: "macos", home: "/Users/me", archive_dir: "~/NEXUS_Archive" }, pick_folders: ["/Users/me"],
  hygiene: { items: Array.from({ length: 20000 }, (_, i) => ({ path: dir(i) + "repo" + i, changed: i % 3, unpushed: i % 2, problem: null })), unusual: [] },
  backup_check_run: Array.from({ length: 20000 }, (_, i) => ({ path: dir(i) + "proj" + i, name: "proj" + i, risk: "watch", reasons: ["Only one copy found."] })),
  images_find: { groups: Array.from({ length: 10000 }, (_, i) => ({ looks_identical: false, max_distance: 3, members: [0, 1].map((k) => ({ path: dir(i) + "IMG_" + i + "_" + k + ".png", size: 4e6 - k, width: 800, height: 600, mtime: 1 })) })), images_checked: 20000, images_unreadable: 0, images_unsupported: 0, images_flat: 0, truncated: false },
  pick_folder: "/Volumes/Backup/Documents",
  verify_folders: { original: "/o", copy: "/c", files_in_original: 900000, files_in_copy: 850000, same: 700000, identical: false, incomplete: false, truncated: true,
    missing: Array.from({ length: 2000 }, (_, i) => ({ path: dir(i) + "missing_" + i + ".dat", detail: "1000 bytes, not in the copy" })),
    different: Array.from({ length: 2000 }, (_, i) => ({ path: dir(i) + "changed_" + i + ".dat", detail: "same size, different content" })),
    extra: Array.from({ length: 2000 }, (_, i) => ({ path: dir(i) + "extra_" + i + ".dat", detail: "10 bytes, only in the copy" })), unchecked: [], unreadable_folders: [] },
  archive_find: Array.from({ length: 200 }, (_, i) => ({ batch_id: "b" + (i % 7), original: dir(i) + "doc" + i + ".txt", archived: "/a/" + dir(i) + "doc" + i + ".txt", size: 10 * i, archived_at: now - i * D, label: null, missing: i % 40 === 0 })),
  rebuildable_find: { items: Array.from({ length: 20000 }, (_, i) => ({ path: dir(i) + "proj" + i + "/node_modules", kind: "node_modules", project: dir(i) + "proj" + i, bytes: 1e6 + i, files: 100, size_is_lower_bound: false, project_last_touched: now - 400 * D, days_idle: 400, regenerate: "npm ci" })), total_bytes: 2e10, unreadable_folders: [], age_unknown: 0, truncated: true },
  archive_batches: [], archive_overview_get: [], home_summary: { archive: { batches: 0, files_in_archive: 0, bytes_in_archive: 0, last_batch_at: null, last_label: null }, archive_dir: "/a", pending_files: 0, pending_bytes: 0, watching: 0, problems: [] },
  monitor_status: { pending: 0, pending_bytes: 0, watching: [], problems: [] }, pins_get: [], recent: [], scheduled_result_take: null, profiles_get: [], packs_list: [],
  rules_get: { rules: [], error: null }, settings_get: { secret_scan_enabled: false, weekly_summary_enabled: false, last_summary_week: 0 },
  'plugin:event|listen': 1, 'plugin:event|unlisten': null, autostart_get: false,
};
// Tabs under "More tools" are only on the page once that button is pressed.
async function clickTab(page, sel, opts) {
  if (!(await page.locator(sel).count())) await page.locator(".more-btn:not([disabled])").click({ timeout: 500 }).catch(() => {});
  return page.click(sel, opts);
}

const browser = await chromium.launch();
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const ctx = await browser.newContext({ viewport: { width: 1100, height: 760 } });
const page = await ctx.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e).slice(0, 200)));
page.on("console", (m) => { if (m.type() === "error") errors.push(m.text().slice(0, 200)); });
await page.addInitScript(({ answers, report }) => {
  window.__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } }, transformCallback: (cb) => { const id = Math.floor(Math.random() * 1e9); window["_" + id] = cb; return id; }, unregisterCallback: () => {},
    invoke: async (cmd) => (cmd === "scan" ? report : cmd in answers ? answers[cmd] : null) };
}, { answers, report });
await page.route("http://nexus.test/**", async (route) => { let p = new URL(route.request().url()).pathname; if (p === "/") p = "/index.html";
  try { await route.fulfill({ body: await readFile(path.join(dist, p)), contentType: types[path.extname(p)] || "application/octet-stream" }); } catch { await route.fulfill({ status: 404, body: "" }); } });
page.setDefaultTimeout(60000);
await page.goto("http://nexus.test/"); await page.waitForSelector(".home");
await page.click("text=Add folder…");
let t0 = Date.now();
await page.click("button.primary"); await page.waitForSelector(".tabs .tab");
const rows = [];
const measure = async (label) => {
  const m = await page.evaluate(() => ({ nodes: document.getElementsByTagName("*").length, heap: performance.memory ? Math.round(performance.memory.usedJSHeapSize / 1048576) : null }));
  rows.push({ label, ms: Date.now() - t0, ...m });
};
await measure("scan shown");
const tabs = [["True duplicates"], ["Duplicate folders"], ["Similar names"], ["Projects"], ["Sensitive names"], ["Git check", "Check all projects"], ["Only here?", "Check my projects"], ["Pictures", "Find look-alike pictures"], ["Rebuildable", "Find rebuildable folders"], ["Verify a copy", "Choose original…"], ["Verify a copy", "Choose copy…"], ["Verify a copy", "Compare"], ["Find archived", "Find"], ["History"], ["Home"]];
for (const [tab, button] of tabs) {
  t0 = Date.now();
  await clickTab(page, `.tabs .tab:has-text("${tab}")`).catch(() => {});
  if (tab === "Find archived") await page.fill('input[aria-label="Search archived files"]', "doc").catch(() => {});
  if (button) await page.click(`button:has-text("${button}")`).catch(() => {});
  await page.waitForTimeout(50);
  await measure(tab);
}
// Responsiveness: a click must be handled within a second while the largest tab is showing.
await clickTab(page, '.tabs .tab:has-text("True duplicates")');
t0 = Date.now();
await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
const frameMs = Date.now() - t0;
// Scrolling to the bottom and back.
t0 = Date.now();
await page.evaluate(async () => { const el = document.scrollingElement; el.scrollTop = el.scrollHeight; await new Promise((r) => requestAnimationFrame(r)); el.scrollTop = 0; });
const scrollMs = Date.now() - t0;
console.log(JSON.stringify({ groups: GROUPS, projects: PROJECTS, rows, frameMs, scrollMs, errors }, null, 1));
await browser.close();
// Long lists are drawn a page at a time, so no tab may ever draw more than a few thousand elements.
const bad = rows.filter((r) => r.ms > 3000 || r.nodes > 20000 || (r.heap && r.heap > 800));
if (bad.length || errors.length || frameMs > 1000) { console.log("PROBLEMS", JSON.stringify({ bad, errors, frameMs })); process.exit(1); }
