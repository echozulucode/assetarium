// WP-68 screenshots: catalog management (new catalog, add pack with preflight, progress, packs
// view, locate). Playwright + system Chrome, Iconarium's pattern (scripts/screenshots.mjs).
//
//   node docs/evidence/phase6/wp-68/shots.mjs                  mock backend (starts Vite --mode mock)
//   BACKEND=bridge PACK_DIR=<synthetic pack> node docs/…/shots.mjs
//        bridge on :1430 started with --allow-writes on an EMPTY synthetic catalog, Vite --mode bridge
//        on :1420; PACK_DIR is a synthetic pack folder (never a real asset folder: art is commercial).
// PNGs go next to this script (mock-*.png / bridge-*.png). Exits non-zero on a page or console error.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const BRIDGE = process.env.BACKEND === "bridge";
const OUT = path.dirname(fileURLToPath(import.meta.url));
const PORT = BRIDGE ? 1420 : 5268;
const BASE = process.env.BASE ?? `http://localhost:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errors = [];

async function startServer() {
  if (BRIDGE) return null; // `npx vite --mode bridge` runs already (port 1420, the bridge's allowed origin)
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
const browser = await chromium.launch({ executablePath: process.env.CHROME_PATH ?? "/usr/bin/google-chrome", args: ["--no-sandbox"] });
const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
const page = await ctx.newPage();
let allow = [];
page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
page.on("console", (m) => {
  if (m.type() !== "error") return;
  if (allow.some((re) => re.test(m.text()))) return;
  errors.push(`console: ${m.text()}`);
});
page.on("response", (r) => {
  if (r.status() >= 400) console.log(`response ${r.status()} ${r.request().method()} ${r.url().replace(/\?.*$/, "")}`);
});
const prefix = BRIDGE ? "bridge" : "mock";
const shot = async (name) => {
  await page.screenshot({ path: path.join(OUT, `${prefix}-${name}.png`) });
  console.log("saved", `${prefix}-${name}`);
};
const dialog = (label) => page.getByRole("dialog", { name: label });

try {
  if (!BRIDGE) {
    // 1. Setup screen: New catalog.
    await page.goto(`${BASE}/?mock=empty`);
    await page.waitForSelector("text=Open your asset catalog");
    await sleep(300);
    await shot("01-setup");
    await page.getByRole("button", { name: "New catalog…" }).click();
    await dialog("New catalog").getByLabel("Catalog folder").fill("C:\\Projects\\assetarium-catalog");
    await page.waitForSelector("[data-testid=git-option] input[type=checkbox]");
    await sleep(250);
    await shot("02-new-catalog");
    await dialog("New catalog").getByRole("button", { name: "Create and open" }).click();
    await page.waitForSelector("[data-testid=empty-catalog]");
    await sleep(600);
    await shot("03-empty-catalog");

    // 2. Add pack: KayKit-like folder (nested repository, large folder), then the Kenney root.
    await page.getByRole("button", { name: "Add pack…" }).first().click();
    const add = dialog("Add pack");
    await add.locator("#add-pack-dir").fill("C:\\resources\\game-assets\\The Complete KayKit Collection v6.1");
    await add.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[data-testid=preflight]");
    await sleep(300);
    await shot("04-add-pack-preflight");
    await add.getByRole("button", { name: "Ignore it" }).click();
    await add.getByLabel("Pack ID").fill("kaykit-complete");
    await add.getByLabel("License").fill("CC0-1.0");
    await sleep(200);
    await shot("05-add-pack-form");

    await add.locator("#add-pack-dir").fill("C:\\resources\\game-assets\\Kenney Game Assets All-in-1 3.5.0");
    await add.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[data-note=kenney_bundle_root]");
    await sleep(300);
    await shot("06-add-pack-kenney-root");

    await add.locator("#add-pack-dir").fill("C:\\Projects\\assetarium-catalog\\packs");
    await add.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[data-note=inside_catalog]");
    await sleep(300);
    await shot("07-add-pack-refused");

    // 3. Add for real: progress in the status bar, then the gallery.
    await add.locator("#add-pack-dir").fill("C:\\resources\\game-assets\\Kenney Game Assets All-in-1 3.5.0\\3D assets");
    await add.getByRole("button", { name: "Check" }).click();
    await page.waitForFunction(() => document.querySelector("[aria-label='Pack ID']")?.value === "kenney-3d-assets");
    await add.getByTestId("add-pack-submit").click();
    await page.waitForSelector("[data-job=pack]");
    await sleep(1400);
    await shot("08-adding-progress");
    await page.waitForSelector("[data-asset-id]", { timeout: 20000 });
    await sleep(1200);
    await shot("09-adding-gallery-appears");
    await page.waitForSelector("[data-job=pack]", { state: "detached", timeout: 20000 });
    await sleep(500);
    await shot("10-pack-added");

    // 4. Packs view with a missing folder and Locate.
    await page.goto(`${BASE}/`);
    await page.waitForSelector("[data-asset-id]");
    await page.getByRole("button", { name: /Assetarium/ }).click();
    await page.getByRole("menuitem", { name: /Packs…/ }).click();
    await page.waitForSelector("tr[data-root=missing]");
    await sleep(300);
    await shot("11-packs");
    await dialog("Packs").getByRole("button", { name: "Locate…" }).click();
    await dialog("Packs").getByLabel("New folder").fill("D:\\other\\place");
    allow = [/status of 403/];
    await dialog("Packs").getByRole("button", { name: "Verify and use" }).click();
    await page.waitForSelector("[data-testid=locate] [role=alert]");
    await sleep(300);
    await shot("12-locate-mismatch");
    await dialog("Packs").getByLabel("New folder").fill("E:\\game-assets\\moved-pack");
    await dialog("Packs").getByRole("button", { name: "Verify and use" }).click();
    await page.waitForFunction(() => !document.querySelector("tr[data-root=missing]"));
    await sleep(500);
    await shot("13-located");
  } else {
    const dir = process.env.PACK_DIR;
    if (!dir) throw new Error("PACK_DIR (a synthetic pack folder) is required with BACKEND=bridge");
    await page.goto(`${BASE}/`);
    await page.waitForSelector("[data-testid=empty-catalog]");
    await sleep(400);
    await shot("01-empty-catalog");
    await page.getByRole("button", { name: "Add pack…" }).first().click();
    const add = dialog("Add pack");
    await add.locator("#add-pack-dir").fill(dir);
    await add.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[data-testid=preflight]");
    await sleep(300);
    await shot("02-preflight");
    if (await add.getByRole("button", { name: "Ignore it" }).count()) await add.getByRole("button", { name: "Ignore it" }).click();
    await add.getByLabel("License").fill("CC0-1.0");
    await add.getByTestId("add-pack-submit").click();
    await page.waitForSelector("[data-job=pack] .rounded-full");
    await sleep(300);
    await shot("03-adding-progress");
    await page.waitForSelector("[data-job=pack]", { state: "detached", timeout: 120000 });
    await page.waitForSelector("[data-asset-id] img", { timeout: 30000 });
    await sleep(1500);
    await shot("04-pack-added");
    await page.getByRole("button", { name: /Assetarium/ }).click();
    await page.getByRole("menuitem", { name: /Packs…/ }).click();
    await page.waitForSelector("tr[data-pack]");
    await sleep(300);
    await shot("05-packs");
  }
} catch (e) {
  errors.push(`script: ${e.stack ?? e}`);
  await page.screenshot({ path: path.join(OUT, `${prefix}-failure.png`) }).catch(() => {});
} finally {
  await browser.close();
  server?.kill();
}
if (errors.length) {
  console.error(errors.join("\n"));
  process.exit(1);
}
