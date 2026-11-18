// Screenshots of the UI states (Iconarium's pattern: Playwright + the system Chrome).
//
//   npm run screenshots                      mock backend, starts its own Vite dev server
//   BACKEND=bridge npm run screenshots       real catalog through `just bridge` (bridge on :1430 must be running)
//   node scripts/screenshots.mjs --base http://localhost:1420   use a server that is already running
//
// Writes docs/evidence/phase4-6/wp-62/*.png and exits non-zero on any console error or page error.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir } from "node:fs/promises";
import path from "node:path";

const args = process.argv.slice(2);
const arg = (name, def) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 ? args[i + 1] : def;
};
const BRIDGE = process.env.BACKEND === "bridge";
const PORT = BRIDGE ? 1420 : 5199;
const BASE = arg("base", `http://localhost:${PORT}`);
const OUT = path.resolve(arg("out", BRIDGE ? "docs/evidence/phase4-6/wp-62/bridge" : "docs/evidence/phase4-6/wp-62"));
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

async function newPage(query = "") {
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (m) => m.type() === "error" && errors.push(`console: ${m.text()}`));
  await page.goto(`${BASE}/${query}`);
  return page;
}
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

try {
  // 1. Setup screen (no catalog)
  {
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
  }

  // 2. Gallery
  const page = await newPage();
  await ready(page);
  await shot(page, "03-gallery");

  // 3. Search with the shared grammar, a bad regex, no results, syntax help
  await search(page, "door -broken");
  await shot(page, "04-search-words");
  await page.locator("input[aria-label='Search assets']").fill("re:door_(wood");
  await page.keyboard.press("Enter");
  await sleep(400);
  await shot(page, "05-search-bad-regex");
  await search(page, "flux capacitor");
  await shot(page, "06-no-results");
  await page.locator("input[aria-label='Search assets']").fill("");
  await page.keyboard.press("Enter");
  await sleep(300);
  await page.getByRole("button", { name: "Search syntax" }).click();
  await sleep(250);
  await shot(page, "07-syntax-help");
  await page.keyboard.press("Escape");

  // 4. Facets applied (pack + tag + format) with chips
  await page.getByRole("checkbox", { name: /Dungeon Kit/ }).first().click();
  await sleep(500);
  await page.getByRole("checkbox", { name: /^wood/ }).first().click();
  await sleep(500);
  await page.getByRole("checkbox", { name: /^glb/ }).first().click();
  await sleep(700);
  await shot(page, "08-facets-applied");

  // 5. Multi-select (click, shift-click, ctrl-click) with the floating bar and the detail summary
  await page.getByRole("button", { name: "Clear all" }).first().click();
  await sleep(500);
  await search(page, "crate");
  await cards(page).nth(1).click();
  await cards(page).nth(4).click({ modifiers: ["Shift"] });
  await cards(page).nth(7).click({ modifiers: ["Control"] });
  await sleep(500);
  await shot(page, "09-multi-select");

  // 6. Detail panels: model, image, audio
  const detail = async (q, name, nth = 0) => {
    await search(page, q);
    await cards(page).nth(nth).click();
    await page.waitForSelector("[data-detail-id]");
    await sleep(700);
    await shot(page, name);
  };
  await detail("barrel", "10-detail-model");
  await detail("grass", "11-detail-image");
  await detail("door_creak", "12-detail-audio");

  // 7. Facets panel in the filtered state with the folder tree open
  await search(page, "");
  await page.getByRole("button", { name: "Expand" }).first().click();
  await sleep(500);
  await page.getByRole("button", { name: "Expand" }).nth(1).click();
  await sleep(400);
  await shot(page, "13-folder-tree");

  // 8. Jobs running in the status bar
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("menuitem", { name: "Analyze packs" }).click();
  await sleep(1100);
  await shot(page, "14-job-progress");
  await page.context().close();
} finally {
  await browser.close();
  server?.kill();
}
if (errors.length) {
  console.log("\nPage errors:\n" + [...new Set(errors)].join("\n"));
  process.exitCode = 1;
}
