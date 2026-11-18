// Screenshots of the UI states (Iconarium's pattern: Playwright + the system Chrome).
//
//   npm run screenshots                      mock backend, starts its own Vite dev server
//   BACKEND=bridge npm run screenshots       real catalog through `just bridge` (bridge on :1430 must be running)
//   node scripts/screenshots.mjs --base http://localhost:1420   use a server that is already running
//   --config shots.json (or SHOT_CONFIG)     queries and facet names for your catalog (see DEFAULTS)
//   --out DIR                                where the PNGs go
//
// Mock: writes docs/evidence/phase4-6/wp-62/*.png. Bridge (WP-66 D3): mock-only states (the setup
// screen) are skipped, queries come from the config or from the catalog itself (the first card's
// name), facets are the first values shown, and the PNGs go to a temporary folder OUTSIDE the
// repository unless --out says otherwise: a real catalog's art is usually commercial and must not
// be committed. Exits non-zero on any console error or page error.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import os from "node:os";
import path from "node:path";

const args = process.argv.slice(2);
const arg = (name, def) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : def;
};
const BRIDGE = process.env.BACKEND === "bridge";
const PORT = BRIDGE ? 1420 : 5199;
const BASE = arg("base", `http://localhost:${PORT}`);
const OUT = path.resolve(arg("out", BRIDGE ? path.join(os.tmpdir(), "assetarium-screenshots") : "docs/evidence/phase4-6/wp-62"));

/** Per-state inputs. `facets`: checkbox-name patterns (regex source), clicked in order; empty
 *  clicks the first value of the first groups. `details`: [query, shot name] pairs; empty shows
 *  the first card of the gallery. A missing `words` or `multi` comes from the first card's name. */
const DEFAULTS = {
  mock: {
    words: "door -broken",
    badRegex: "re:door_(wood",
    noResults: "flux capacitor",
    facets: ["Dungeon Kit", "^wood", "^glb"],
    multi: "crate",
    details: [
      ["barrel", "10-detail-model"],
      ["grass", "11-detail-image"],
      ["door_creak", "12-detail-audio"],
    ],
    jobs: true,
  },
  bridge: { badRegex: "re:(unclosed", noResults: "zz-no-such-asset-zz", facets: [], details: [], jobs: false },
};
const configPath = arg("config", process.env.SHOT_CONFIG);
const CONFIG = { ...DEFAULTS[BRIDGE ? "bridge" : "mock"], ...(configPath ? JSON.parse(readFileSync(configPath, "utf8")) : {}) };
if (BRIDGE && process.env.SHOT_JOBS === "1") CONFIG.jobs = true; // needs `just bridge --allow-writes`
const CHROME = [process.env.CHROME_PATH, "/usr/bin/google-chrome", "/opt/pw-browsers/chromium-1194/chrome-linux/chrome"].filter(Boolean).find((p) => existsSync(p));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function startServer() {
  if (args.includes("--base")) return null;
  const child = spawn("npx", ["vite", "--port", String(PORT), "--strictPort", ...(BRIDGE ? ["--mode", "bridge"] : ["--mode", "mock"])], { stdio: "ignore" });
  for (let i = 0; i < 60; i++) {
    try {
      if ((await fetch(BASE)).ok) return child;
    } catch {
      /* not up yet */
    }
    await sleep(250);
  }
  child.kill();
  throw new Error("Vite did not start");
}

await mkdir(OUT, { recursive: true });
const server = await startServer();
const browser = await chromium.launch({ executablePath: CHROME, args: ["--no-sandbox"] });
const errors = [];
let expectInvalid = false;

async function newPage(query = "") {
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() !== "error") return;
    // Through the bridge, the bad-regex step's `search` is answered 400 (`invalid`) on purpose.
    if (expectInvalid && /status of 400/.test(m.text())) return;
    errors.push(`console: ${m.text()}`);
  });
  await page.goto(`${BASE}/${query}`);
  return page;
}
if (BRIDGE && !args.includes("--out")) console.log(`bridge screenshots go to ${OUT} (outside the repository)`);
const shot = async (page, name) => {
  await page.screenshot({ path: path.join(OUT, `${name}.png`) });
  console.log("saved", name);
};
const cards = (page) => page.locator("[data-asset-id]");
async function ready(page) {
  await page.waitForSelector("[data-ready='1'] img", { timeout: 20000 });
  await sleep(500);
}
async function search(page, q) {
  await page.locator("input[aria-label='Search assets']").fill(q);
  await page.keyboard.press("Enter");
  await sleep(500);
  if (await page.locator("[role=grid]").count()) await page.locator("[role=grid]").focus();
}

/** A query that matches something in any catalog: the first word of the first card's name. */
async function firstWord(page) {
  const name = (await cards(page).first().getAttribute("title")) ?? "";
  return name.split(/[\s_.\-/]+/).find((w) => w.length >= 2 && !/^\d+$/.test(w)) ?? "";
}

try {
  // 1. Setup screen (no catalog): mock only, it needs `?mock=empty`.
  if (!BRIDGE) {
    const page = await newPage("?mock=empty");
    await page.waitForSelector("text=Open your asset catalog");
    await sleep(300);
    await shot(page, "01-setup");
    // an invalid folder shows the inline error
    await page.getByLabel("Catalog folder").fill("D:\\game-assets\\some-pack\\catalog");
    await page.getByRole("button", { name: "Open", exact: true }).click();
    await page.waitForSelector("[role=alert]");
    await sleep(200);
    await shot(page, "02-setup-error");
    await page.context().close();
  } else console.log("skipped 01-setup, 02-setup-error (mock only)");

  // 2. Gallery
  const page = await newPage();
  await ready(page);
  await shot(page, "03-gallery");
  const word = await firstWord(page);

  // 3. Search with the shared grammar, a bad regex, no results, syntax help
  await search(page, CONFIG.words ?? word);
  await shot(page, "04-search-words");
  expectInvalid = BRIDGE;
  await page.locator("input[aria-label='Search assets']").fill(CONFIG.badRegex);
  await page.keyboard.press("Enter");
  await sleep(400);
  await shot(page, "05-search-bad-regex");
  expectInvalid = false;
  await search(page, CONFIG.noResults);
  await shot(page, "06-no-results");
  await page.locator("input[aria-label='Search assets']").fill("");
  await page.keyboard.press("Enter");
  await sleep(300);
  await page.getByRole("button", { name: "Search syntax" }).click();
  await sleep(250);
  await shot(page, "07-syntax-help");
  await page.keyboard.press("Escape");

  // 4. Facets applied with chips
  const filters = page.locator("aside[aria-label='Filters']");
  if (CONFIG.facets.length) {
    for (const f of CONFIG.facets) {
      await filters.getByRole("checkbox", { name: new RegExp(f) }).first().click();
      await sleep(500);
    }
  } else {
    // The first value of each of the first groups that have one (pack, kind, ...).
    for (const section of (await filters.locator("section").all()).slice(1, 4)) {
      const box = section.getByRole("checkbox").first();
      if (await box.count()) {
        await box.click();
        await sleep(500);
      }
    }
  }
  await sleep(200);
  await shot(page, "08-facets-applied");

  // 5. Multi-select (click, shift-click, ctrl-click) with the floating bar and the detail summary
  await page.getByRole("button", { name: "Clear all" }).first().click();
  await sleep(500);
  await search(page, CONFIG.multi ?? "");
  await cards(page).nth(1).click();
  await cards(page).nth(4).click({ modifiers: ["Shift"] });
  await cards(page).nth(7).click({ modifiers: ["Control"] });
  await sleep(500);
  await shot(page, "09-multi-select");

  // 6. Detail panels (mock: model, image, audio)
  const detail = async (q, name, nth = 0) => {
    await search(page, q);
    await cards(page).nth(nth).click();
    await page.waitForSelector("[data-detail-id]");
    await sleep(700);
    await shot(page, name);
  };
  if (CONFIG.details.length) for (const [q, name] of CONFIG.details) await detail(q, name);
  else await detail("", "10-detail");

  // 7. Facets panel with the folder tree open
  await search(page, "");
  await page.getByRole("button", { name: "Expand" }).first().click();
  await sleep(500);
  if ((await page.getByRole("button", { name: "Expand" }).count()) > 1) await page.getByRole("button", { name: "Expand" }).nth(1).click();
  await sleep(400);
  await shot(page, "13-folder-tree");

  // 8. Jobs running in the status bar (the bridge serves start_job only with --allow-writes)
  if (CONFIG.jobs) {
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("menuitem", { name: "Analyze packs" }).click();
    await sleep(1100);
    await shot(page, "14-job-progress");
  } else console.log("skipped 14-job-progress (SHOT_JOBS=1 with `just bridge --allow-writes`)");
  await page.context().close();
} finally {
  await browser.close();
  server?.kill();
}
if (errors.length) {
  console.log("\nPage errors:\n" + [...new Set(errors)].join("\n"));
  process.exitCode = 1;
}
