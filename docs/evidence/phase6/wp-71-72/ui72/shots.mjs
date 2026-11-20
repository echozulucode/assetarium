// WP-72U screenshots (mock phase): STL and 3DS in the model viewer, the raster viewer for SVG, SWF,
// TMX and DXF, the TSX sheet, the MAT preview with its property table, the Format facet with hidden
// formats and the status-bar note, and the Hidden formats dialog. Playwright + system Chrome, as
// WP-71U's shots.mjs. The pictures are the mock's generated format samples (nothing from a pack).
//
//   node docs/evidence/phase6/wp-71-72/ui72/shots.mjs     mock backend (starts Vite --mode mock)
//   BASE=http://localhost:5272 node docs/…/shots.mjs     use a server that is already running
//
// PNGs go next to this script (mock-*.png). Also checks that a DPR 2 display asks for the 2048
// render. Exits non-zero on a page or console error.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const OUT = path.dirname(fileURLToPath(import.meta.url));
const PORT = 5273;
const BASE = process.env.BASE ?? `http://localhost:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errors = [];

async function startServer() {
  if (process.env.BASE) return null;
  const child = spawn("npx", ["vite", "--port", String(PORT), "--strictPort", "--mode", "mock"], { stdio: "ignore" });
  for (let i = 0; i < 80; i++) {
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

const server = await startServer();
const browser = await chromium.launch({ executablePath: process.env.CHROME_PATH ?? "/usr/bin/google-chrome", args: ["--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });

async function open(dpr = 1) {
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: dpr });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(`console: ${m.text()}`);
  });
  await page.goto(BASE);
  await page.waitForSelector("[data-asset-id]", { timeout: 20000 });
  await sleep(400);
  return page;
}

const shot = async (page, name) => {
  await page.screenshot({ path: path.join(OUT, `mock-${name}.png`) });
  console.log("saved", `mock-${name}`);
};
const showAsset = async (page, q) => {
  await page.locator("input[aria-label='Search assets']").fill(q);
  await sleep(700);
  await page.locator("[data-asset-id]").first().click();
  await page.waitForSelector(`[data-detail-id]`);
};

try {
  const page = await open();

  // Models: STL (binary) and 3DS (texture resolved by lowercase basename).
  for (const [q, name] of [["gear_bracket", "01-stl"], ["supply_crate", "02-3ds"]]) {
    await showAsset(page, q);
    await page.waitForSelector("[data-viewer=model][data-loading='0'][data-tris]:not([data-tris=''])", { timeout: 20000 });
    await sleep(600);
    await shot(page, name);
  }

  // Raster viewer: PNG renders from the thumb protocol only.
  for (const [q, name] of [["badge_shield", "03-svg-raster"], ["intro_scene", "04-swf-raster"], ["meadow_map", "05-tmx-raster"], ["floor_plan", "07-dxf-raster"]]) {
    await showAsset(page, q);
    await page.waitForSelector("[data-viewer=raster][data-loaded='1']", { timeout: 20000 });
    await sleep(400);
    await shot(page, name);
  }

  // TSX: the existing sheet viewer with the tileset's grid.
  await showAsset(page, "meadow_tiles");
  await page.waitForSelector("[data-viewer=sheet][data-cols='8'][data-rows='6']", { timeout: 20000 });
  await sleep(400);
  await shot(page, "06-tsx-sheet");

  // MAT: the shaded-sphere render with the property table below it.
  await showAsset(page, "brick_wall_mat");
  await page.waitForSelector("[data-viewer=raster][data-loaded='1']", { timeout: 20000 });
  await page.waitForSelector("[data-testid=material-table]");
  await sleep(400);
  await shot(page, "08-mat-panel");

  // Format facet: alphabetical, url and xml marked hidden; the status-bar note.
  await page.locator("input[aria-label='Search assets']").fill("");
  await sleep(800);
  const filters = page.locator("aside[aria-label='Filters']");
  for (const t of ["Folders", "Pack", "Kind", "Category", "Tags"]) {
    const b = filters.getByRole("button", { name: new RegExp(`^${t}`) }).first();
    if ((await b.getAttribute("aria-expanded")) === "true") await b.click();
  }
  const formatSection = filters.locator("section", { has: page.getByRole("button", { name: /^Format/ }) });
  await formatSection.getByRole("button", { name: /^Show \d+ more/ }).click();
  await page.waitForSelector("[data-testid=hidden-note]");
  await page.mouse.move(700, 880);
  await sleep(300);
  await shot(page, "09-facet-hidden-formats");

  // The dialog, opened from the note's "change".
  await page.getByTestId("hidden-note").getByRole("button", { name: "change" }).click();
  await page.waitForSelector("[data-testid=hidden-formats-dialog] [data-format=xml]");
  await page.locator("[data-testid=hidden-formats-dialog] [data-format=xml]").scrollIntoViewIfNeeded();
  await page.mouse.move(10, 10);
  await sleep(300);
  await shot(page, "10-hidden-formats-dialog");
  await page.context().close();

  // DPR 2: the raster viewer asks for the 2048 render.
  const hi = await open(2);
  await showAsset(hi, "badge_shield");
  await hi.waitForSelector("[data-viewer=raster][data-loaded='1']", { timeout: 20000 });
  const size = await hi.locator("[data-viewer=raster]").getAttribute("data-view-size");
  const natural = await hi.locator("[data-testid=raster-image]").evaluate((im) => `${im.naturalWidth}x${im.naturalHeight}`);
  console.log(`DPR 2: data-view-size=${size}, loaded render ${natural}`);
  if (size !== "2048" || natural !== "2048x2048") errors.push(`DPR 2 asked for ${size} (${natural}), expected 2048`);
  await hi.context().close();
} finally {
  await browser.close();
  server?.kill();
}
if (errors.length) {
  console.log("\nErrors:\n" + [...new Set(errors)].join("\n"));
  process.exitCode = 1;
}
