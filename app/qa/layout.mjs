// Measures the built interface in awkward states: narrow and wide windows, light and dark, 200% zoom,
// very long names, every tab. Reports horizontal overflow, clipped buttons, tiny text and low contrast.
import { createRequire } from "node:module";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_CORE || "/Users/mohamednayel/Desktop/book-store-tests/node_modules/playwright-core");
const dist = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", "dist");
const now = Math.floor(Date.now() / 1000), D = 86400, G = 1024 ** 3;
const long = "very-long-project-name-" + "x".repeat(150);
const P = (n, p, g, d) => ({ name: n, path: p, stack: ["Java", "Maven", "Gradle"], has_git: g, branch: g ? "feature/" + "y".repeat(90) : null, detached: false, remote: g ? "https://example.com/" + "z".repeat(150) + ".git" : null, last_modified: now - d * D });
const report = {
  files_scanned: 123456, walk_ms: 80, hash_ms: 120, skipped: [{ path: "/c/locked" + "/deep".repeat(30), reason: "permission denied" }], roots: ["/c"],
  duplicates: { groups: [{ hash: "h", size: 5e8, paths: ["/c/" + "a/".repeat(25) + "file.bin", "/c/b/" + "n".repeat(120) + ".bin"], wasted_bytes: 5e8, noise: false }], files_considered: 9, partial_hashed: 1, full_hashed: 1, unreadable: [] },
  duplicate_folders: [], similar: [{ kind: "VersionedName", base: "report", paths: ["/c/report.txt", "/c/report_v2.txt"] }], secret_name_warnings: [{ path: "/c/.env", reason: "environment file" }],
  projects: [P(long, "/c/" + long, true, 1), P("日本語のプロジェクト", "/c/日本語", false, 9), P("😀 emoji", "/c/😀", true, 400)],
  repeated_projects: [{ name: long, paths: ["/c/" + long, "/d/" + long] }],
  changes: { since: now - D, new_large: [["/c/big.iso", 6e8]], gone_large: 1, grown: [{ path: "/c/data", from: 0, to: 5e8 }], files_delta: 12, bytes_delta: 1e9, wasted_delta: 2 * G },
  biggest_folders: [{ path: "/c/data", bytes: 9 * G, files: 10 }], disk: { total: 500 * G, free: 5 * G, level: "critical" },
};
const answers = {
  app_info: { version: "0.3.0", commit: "abc1234", os: "windows", home: "C:\\Users\\Me", archive_dir: "~\\NEXUS_Archive" }, pick_folders: ["/c"],
  archive_batches: [{ batch_id: "b", created_at: now - D, moves: [{ from: "/c/" + "q/".repeat(30) + "f.txt", to: "/a/f.txt", size: 5 }], moved: [{ from: "/c/" + "q/".repeat(30) + "f.txt", to: "/a/f.txt", size: 5 }], undone: false, label: "Rules: " + "L".repeat(80) }],
  home_summary: { archive: { batches: 3, files_in_archive: 41, bytes_in_archive: 7e8, last_batch_at: now - 2 * D, last_label: "Rules: x" }, archive_dir: "/a", pending_files: 7, pending_bytes: 1e7, watching: 2, problems: ["rules.json: line 3: " + "unknown field ".repeat(12)] },
  monitor_status: { pending: 7, pending_bytes: 1e7, watching: ["/c"], problems: [] }, pins_get: [{ path: "/c/" + long, exists: true }, { path: "/Volumes/USB/x", exists: false }],
  recent: [{ path: "/c/" + "d/".repeat(20) + "file-with-a-very-long-name-" + "n".repeat(100) + ".txt", size: 2e6, mtime: now - 3600, score: 1 }], scheduled_result_take: null,
  profiles_get: [{ name: "P".repeat(40), folders: ["/c", "/d"], schedule: "daily", last_scanned: now - 3 * D, missing: ["/d"] }], packs_list: [{ id: "installers", title: "Old installers", about: "x ".repeat(60), rules: 2 }],
  rules_get: { rules: [{ name: "R".repeat(60), enabled: true, watch: "~/Downloads", extensions: ["pdf"], name_contains: [], older_than_days: 30, min_size_mb: null, move_to: "~/Docs/" + "m/".repeat(30) }], error: null },
  settings_get: { secret_scan_enabled: true, weekly_summary_enabled: true, last_summary_week: 5 },
  hygiene: { items: [{ path: "/c/" + long, changed: 4, unpushed: 2, problem: null }, { path: "/c/r", changed: null, unpushed: null, problem: "Not checked: " + "x ".repeat(80) }], unusual: [{ path: "/Users/me", why: "A repository in your home folder." }] },
  backup_check_run: [{ path: "/c/" + long, name: long, risk: "at_risk", reasons: ["Not under Git and not in a synced folder: no other copy was found.", "x ".repeat(100)] }],
  images_find: { groups: [{ looks_identical: false, max_distance: 4, members: [{ path: "/c/" + "p/".repeat(25) + "IMG.png", size: 4e6, width: 4000, height: 3000, mtime: 1 }, { path: "/c/s.jpg", size: 4e5, width: 800, height: 600, mtime: 1 }] }], images_checked: 40, images_unreadable: 2, images_unsupported: 5, images_flat: 1, truncated: true },
  archive_overview_get: [{ batch_id: "b", created_at: now - D, label: "L".repeat(90), files: 41, bytes: 7e8, undone: false }],
  secret_check: { findings: [{ path: "/c/" + "s/".repeat(30) + "config.properties", line: 12, kind: "AWS access key" }], files_checked: 210, files_skipped: 14, long_lines_skipped: 2, truncated: false },
  search: { files: [{ path: "/c/" + "d/".repeat(25) + "r.txt", size: 1, mtime: 1, score: 1 }], projects: [{ name: long, path: "/c/" + long, stack: [], has_git: true }] },
  update_check: { current: "0.3.0", latest: "v0.4.0", newer: true, page: "x", message: "A newer version is available: v0.4.0. You have 0.3.0." },
  pick_folder: "/c/" + "very/".repeat(30) + "long-folder-name-" + "x".repeat(120),
  verify_folders: { original: "/o", copy: "/c", files_in_original: 123456, files_in_copy: 123400, same: 123000, identical: false, incomplete: true, truncated: true,
    missing: Array.from({ length: 12 }, (_, i) => ({ path: "deep/".repeat(15) + "missing-file-with-a-very-long-name-" + "n".repeat(90) + i + ".txt", detail: "5000000 bytes, not in the copy" })),
    different: [{ path: "a/b.txt", detail: "original 5 bytes, copy 6 bytes" }], extra: [{ path: "only-here.txt", detail: "3 bytes, only in the copy" }],
    unchecked: [{ path: "locked.txt", detail: "the copy could not be read: " + "permission denied ".repeat(8) }], unreadable_folders: ["/c/locked" + "/deep".repeat(25)] },
  archive_find: Array.from({ length: 6 }, (_, i) => ({ batch_id: "1-ab" + i, original: "/c/" + "q/".repeat(25) + "Budget " + "x".repeat(80) + i + ".xlsx", archived: "/a/" + "z/".repeat(25) + "Budget.xlsx", size: 5e6, archived_at: now - 40 * D, label: i % 2 ? "Rules: " + "L".repeat(70) : null, missing: i === 3 })),
  rebuildable_find: { items: Array.from({ length: 5 }, (_, i) => ({ path: "/c/" + "proj/".repeat(20) + "node_modules", kind: ["node_modules", "rust_target", "python_venv", "gradle_build", "js_build_output"][i], project: "/c/p", bytes: 3 * G, files: 90000, size_is_lower_bound: i === 1, project_last_touched: now - 400 * D, days_idle: 400, regenerate: "python -m venv .venv && .venv/bin/pip install -r requirements.txt  (and more words " + "w".repeat(80) + ")" })), total_bytes: 15 * G, unreadable_folders: ["/c/x"], age_unknown: 2, truncated: false },
  'plugin:event|listen': 1, 'plugin:event|unlisten': null, autostart_get: false,
};
const TABS = [["Home", null], ["True duplicates", null], ["Similar names", null], ["Projects", null], ["Sensitive names", null], ["Git check", "Check all projects"], ["Only here?", "Check my projects"], ["Pictures", "Find look-alike pictures"], ["Rebuildable", "Find rebuildable folders"], ["Verify a copy", "Choose original…"], ["Find archived", "Find"], ["Rules", null], ["Archive", null], ["History", null]];
// Tabs under "More tools" are only on the page once that button is pressed.
async function clickTab(page, sel, opts) {
  if (!(await page.locator(sel).count())) await page.locator(".more-btn:not([disabled])").click({ timeout: 500 }).catch(() => {});
  return page.click(sel, opts);
}

const browser = await chromium.launch();
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
const problems = [];
const configs = [];
for (const scheme of ["light", "dark"]) for (const [w, h] of [[800, 520], [1100, 760], [1920, 1080]]) for (const zoom of [1, 2]) configs.push({ scheme, w, h, zoom });
for (const c of configs) {
  const ctx = await browser.newContext({ viewport: { width: c.w, height: c.h }, colorScheme: c.scheme, deviceScaleFactor: 1 });
  const page = await ctx.newPage();
  await page.addInitScript(({ answers, report }) => {
    window.__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } }, transformCallback: (cb) => { const id = Math.floor(Math.random() * 1e9); window["_" + id] = cb; return id; }, unregisterCallback: () => {},
      invoke: async (cmd) => (cmd === "scan" ? report : cmd in answers ? answers[cmd] : null) };
  }, { answers, report });
  await page.route("http://nexus.test/**", async (route) => { let p = new URL(route.request().url()).pathname; if (p === "/") p = "/index.html";
    try { await route.fulfill({ body: await readFile(path.join(dist, p)), contentType: types[path.extname(p)] || "application/octet-stream" }); } catch { await route.fulfill({ status: 404, body: "" }); } });
  page.setDefaultTimeout(3000);
  await page.goto("http://nexus.test/"); await page.waitForSelector(".home");
  if (c.zoom !== 1) await page.evaluate((z) => { document.documentElement.style.zoom = String(z); }, c.zoom);
  await page.click("text=Add folder…"); await page.click("button.primary"); await page.waitForSelector(".tabs .tab");
  for (const [tab, btn] of TABS) {
    await clickTab(page, `.tabs .tab:has-text("${tab}")`).catch(() => {}); if (btn) await page.click(`button:has-text("${btn}")`).catch(() => {});
    if (tab === "Projects") await page.click('button:has-text("Check for secrets")').catch(() => {});
    await page.waitForTimeout(60);
    const r = await page.evaluate(() => {
      const out = { overflowX: document.documentElement.scrollWidth - document.documentElement.clientWidth, clipped: [], tiny: 0, lowContrast: [] };
      const lum = (rgb) => { const [r, g, b] = rgb.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
      const parse = (s) => {
        const m = s.match(/[\d.]+/g); if (!m) return null; const v = m.slice(0, 4).map(Number);
        // color(srgb 0.97 0.88 0.87 / a): components are 0..1, not 0..255
        if (/^color\(/.test(s)) return [v[0] * 255, v[1] * 255, v[2] * 255, ...(v.length > 3 ? [v[3]] : [])];
        return v;
      };
      const bgOf = (el) => { for (let e = el; e; e = e.parentElement) { const v = parse(getComputedStyle(e).backgroundColor); if (v && (v[3] === undefined || v[3] > 0.5)) return v.slice(0, 3); } return [255, 255, 255]; };
      for (const el of document.querySelectorAll("button, a, input, select, label, p, span, div, h1, h2, h3")) {
        const cs = getComputedStyle(el); if (cs.visibility === "hidden" || cs.display === "none") continue;
        const rect = el.getBoundingClientRect(); if (rect.width === 0 || rect.height === 0) continue;
        const hasText = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim().length > 1);
        if (el.matches("button") && (el.scrollWidth > el.clientWidth + 2) && cs.overflow !== "visible" && cs.textOverflow !== "ellipsis") out.clipped.push(el.textContent.trim().slice(0, 40));
        if (hasText) {
          const fs = parseFloat(cs.fontSize); if (fs < 11) out.tiny++;
          const fg = parse(cs.color), bg = bgOf(el);
          if (fg) { const L1 = lum(fg.slice(0, 3)), L2 = lum(bg), ratio = (Math.max(L1, L2) + 0.05) / (Math.min(L1, L2) + 0.05); const big = fs >= 18.66 || (fs >= 14 && parseInt(cs.fontWeight) >= 700); if (ratio < (big ? 3 : 4.5) && !el.disabled) out.lowContrast.push(`${el.textContent.trim().slice(0, 30)} ${ratio.toFixed(2)}`); }
        }
      }
      const vw = document.documentElement.clientWidth;
      const sticks = [...document.querySelectorAll("body *")].filter((el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.right > vw + 1; });
      out.culprits = sticks.filter((el) => ![...el.children].some((c) => sticks.includes(c))).slice(0, 3)
        .map((el) => `${el.tagName.toLowerCase()}.${String(el.className).slice(0, 24)} in ${el.parentElement.tagName.toLowerCase()}.${String(el.parentElement.className).slice(0, 24)} "${(el.textContent || "").trim().slice(0, 24)}"`);
      const tw = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); out.wideText = [];
      for (let n = tw.nextNode(); n; n = tw.nextNode()) { if (!n.textContent.trim()) continue; const rg = document.createRange(); rg.selectNodeContents(n); const b = rg.getBoundingClientRect(); if (b.right > vw + 1) { const e = n.parentElement; out.wideText.push(`${e.tagName.toLowerCase()}.${String(e.className).slice(0, 20)} "${n.textContent.trim().slice(0, 26)}" right=${Math.round(b.right)} in ${e.parentElement.tagName.toLowerCase()}.${String(e.parentElement.className).slice(0, 20)}`); } }
      out.wideText = out.wideText.slice(0, 3);
      out.clipped = [...new Set(out.clipped)].slice(0, 4); out.lowContrast = [...new Set(out.lowContrast)].slice(0, 4);
      return out;
    });
    if (r.overflowX > 0 || r.clipped.length || r.lowContrast.length || r.tiny) problems.push({ cfg: `${c.scheme} ${c.w}x${c.h} zoom${c.zoom}`, tab, ...r });
  }
  await ctx.close();
}
await browser.close();
console.log(JSON.stringify({ configs: configs.length, tabs: TABS.length, problems }, null, 1));
process.exit(problems.length ? 1 : 0);
