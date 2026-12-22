// Drives the BUILT interface (app/dist) in a browser with a fake backend that answers every
// command with something wrong, and checks that no screen goes blank or throws.
// Run with:  node app/qa/hostile-replies.mjs   (needs `npm run build` first, and Playwright)
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_CORE || "/Users/mohamednayel/Desktop/book-store-tests/node_modules/playwright-core");
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "dist");
const now = Math.floor(Date.now() / 1000);
const proj = (n, p, g) => ({ name: n, path: p, stack: [], has_git: g, branch: g ? "main" : null, detached: false, remote: null, last_modified: now - 86400 });
const report = {
  files_scanned: 5, walk_ms: 1, hash_ms: 1, skipped: [], roots: ["/c"],
  duplicates: { groups: [], files_considered: 0, partial_hashed: 0, full_hashed: 0, unreadable: [] }, duplicate_folders: [], similar: [], secret_name_warnings: [],
  projects: [proj("p", "/c/p", true)], repeated_projects: [],
  changes: { since: null, new_large: [], gone_large: 0, grown: [], files_delta: 0, bytes_delta: 0, wasted_delta: 0 }, biggest_folders: [], disk: { total: 0, free: 0, level: "unknown" },
};
const answers = {
  app_info: { version: "0.3.0", commit: "x", os: "macos", home: "/Users/me", archive_dir: "~" }, pick_folders: ["/c"], pick_folder: "/c/chosen", archive_batches: [],
  home_summary: { archive: { batches: 0, files_in_archive: 0, bytes_in_archive: 0, last_batch_at: null, last_label: null }, archive_dir: "/a", pending_files: 0, pending_bytes: 0, watching: 0, problems: [] },
  monitor_status: { pending: 0, pending_bytes: 0, watching: [], problems: [] }, pins_get: [], recent: [], scheduled_result_take: null, profiles_get: [], packs_list: [],
  rules_get: { rules: [], error: null }, settings_get: { secret_scan_enabled: true, weekly_summary_enabled: false, last_summary_week: null },
  "plugin:event|listen": 1, "plugin:event|unlisten": null, autostart_get: false,
};
const COMMANDS = ["home_summary", "pins_get", "recent", "profiles_get", "settings_get", "packs_list", "archive_overview_get", "hygiene", "backup_check_run", "images_find", "archive_batches", "monitor_status", "rules_get", "search", "secret_check", "update_check", "file_times", "project_changes", "compare", "autostart_get", "scan", "scheduled_result_take", "rules_preview", "archive_preview", "verify_folders", "archive_find", "rebuildable_find", "pick_folder", "archive_undo_file"];
const MODES = ["garbage", "num", "null", "string", "array", "listsofnull", "fail", "failnull"];
const STEPS = [["Home", null], ["Projects", null], ["Git check", "Check all projects"], ["Only here?", "Check my projects"], ["Pictures", "Find look-alike pictures"], ["Rebuildable", "Find rebuildable folders"], ["Verify a copy", "Choose original…"], ["Verify a copy", "Choose copy…"], ["Verify a copy", "Compare"], ["Find archived", "Find"], ["Archive", null], ["History", null], ["Rules", null]];

// Tabs under "More tools" are only on the page once that button is pressed.
async function clickTab(page, sel, opts) {
  if (!(await page.locator(sel).count())) await page.locator(".more-btn:not([disabled])").click({ timeout: 500 }).catch(() => {});
  return page.click(sel, opts);
}

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1100, height: 760 } });
await page.addInitScript(({ answers, report }) => {
  window.__mode = {};
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: (cb) => { const id = Math.floor(Math.random() * 1e9); window["_" + id] = cb; return id; }, unregisterCallback: () => {},
    invoke: async (cmd) => {
      const m = window.__mode[cmd];
      if (m === "garbage") return { unexpected: true };
      if (m === "num") return 5;
      if (m === "null") return null;
      if (m === "string") return "surprise";
      if (m === "array") return [];
      if (m === "listsofnull") return [null, null];
      if (m === "fail") throw "Something went wrong " + "detail ".repeat(20);
      if (m === "failnull") throw null;
      if (cmd === "scan") return report;
      return cmd in answers ? answers[cmd] : null;
    },
  };
}, { answers, report });
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
await page.route("http://nexus.test/**", async (route) => {
  let p = new URL(route.request().url()).pathname; if (p === "/") p = "/index.html";
  try { await route.fulfill({ body: await readFile(path.join(dist, p)), contentType: types[path.extname(p)] || "application/octet-stream" }); }
  catch { await route.fulfill({ status: 404, body: "" }); }
});
page.setDefaultTimeout(2500);

const problems = [];
let runs = 0;
for (const mode of MODES) for (const cmd of COMMANDS) {
  runs++;
  const errors = [];
  const onErr = (e) => errors.push(String(e.message || e));
  page.on("pageerror", onErr);
  await page.goto("http://nexus.test/"); await page.waitForSelector(".home").catch(() => {});
  await page.evaluate(([c, m]) => { window.__mode = { [c]: m }; }, [cmd, mode]);
  await page.click("text=Add folder…").catch(() => {}); await page.click("button.primary").catch(() => {});
  await page.waitForTimeout(120);
  for (const [tab, btn] of STEPS) {
    await clickTab(page, `.tabs .tab:has-text("${tab}")`, { timeout: 600 }).catch(() => {});
    if (tab === "Find archived") await page.fill('input[aria-label="Search archived files"]', "budget").catch(() => {});
    if (btn) await page.click(`button:has-text("${btn}")`, { timeout: 400 }).catch(() => {});
    if (tab === "Projects") for (const b of ["Check for secrets", "Run the secret check", "Check changes"]) await page.click(`button:has-text("${b}")`, { timeout: 300 }).catch(() => {});
    await page.waitForTimeout(40);
  }
  await page.keyboard.press("Control+k"); await page.keyboard.type("ab"); await page.waitForTimeout(160);
  const drew = await page.locator("text=could not be drawn").count();
  const blank = await page.evaluate(() => document.body.innerText.trim().length < 40);
  page.off("pageerror", onErr);
  const real = errors.filter((e) => !/unregisterListener/.test(e));
  if (drew || blank || real.length) problems.push({ mode, cmd, drew, blank, errors: real.slice(0, 2) });
}
await browser.close();
console.log(JSON.stringify({ runs, problems }, null, 1));
process.exit(problems.length ? 1 : 0);
