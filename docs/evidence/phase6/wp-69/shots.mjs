// WP-69 screenshots: Update pack (preflight, staging progress, report, tombstone gate, apply),
// Add pack from a hash listing, Settings > Command line & MCP. Playwright + system Chrome,
// Iconarium's pattern (scripts/screenshots.mjs), as WP-68's shots.mjs.
//
//   node docs/evidence/phase6/wp-69/shots.mjs              mock backend (starts Vite --mode mock)
//   BACKEND=bridge V1=<dir> V2=<dir> LISTING=<file> node docs/…/shots.mjs
//        bridge on :1430 with --allow-writes on an EMPTY synthetic catalog, Vite --mode bridge on
//        :1420; V1/V2 are two releases of a synthetic pack, LISTING a hashlist of V1 (synthetic only:
//        real asset folders are commercial).
// PNGs go next to this script (mock-*.png / bridge-*.png). Exits non-zero on a page or console error.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const BRIDGE = process.env.BACKEND === "bridge";
const OUT = path.dirname(fileURLToPath(import.meta.url));
const PORT = BRIDGE ? 1420 : 5269;
const BASE = process.env.BASE ?? `http://localhost:${PORT}`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errors = [];

async function startServer() {
  if (BRIDGE) return null;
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
const prefix = BRIDGE ? "bridge" : "mock";
const shot = async (name) => {
  await page.screenshot({ path: path.join(OUT, `${prefix}-${name}.png`) });
  console.log("saved", `${prefix}-${name}`);
};
const dialog = (label) => page.getByRole("dialog", { name: label });
const openCatalogMenu = async (item) => {
  await page.getByRole("button", { name: /Assetarium/ }).click();
  await page.getByRole("menuitem", { name: item }).click();
};
const scrollDialog = async (label, where) => {
  await dialog(label).locator(".scroll-quiet").evaluate((el, w) => (el.scrollTop = w === "bottom" ? el.scrollHeight : 0), where);
  await sleep(200);
};

try {
  if (!BRIDGE) {
    await page.goto(`${BASE}/`);
    await page.waitForSelector("[data-asset-id]");
    // 1. Packs view: Update… per pack.
    await openCatalogMenu(/Packs…/);
    await page.waitForSelector("tr[data-pack]");
    await sleep(300);
    await shot("01-packs-update-actions");
    const first = await page.locator("tr[data-pack]").first().getAttribute("data-pack");
    await page.getByTestId(`update-${first}`).click();
    // 2. Preflight of the new release folder.
    const upd = dialog("Update pack");
    await upd.locator("#update-dir").fill("C:\\resources\\game-assets\\Dungeon Kit v2.0");
    await upd.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[data-testid=update-preflight]");
    await sleep(300);
    await shot("02-update-preflight");
    // 3. Staging progress (dialog and status bar).
    await upd.getByTestId("update-stage").click();
    await page.waitForSelector("[data-testid=update-running]");
    await sleep(1600);
    await shot("03-staging-progress");
    // 4. The report.
    await page.waitForSelector("[data-testid=update-report]", { timeout: 15000 });
    await sleep(500);
    await shot("04-report");
    await scrollDialog("Update pack", "bottom");
    await shot("05-report-bottom");
    await upd.getByTestId("update-report").getByRole("button", { name: "Close", exact: true }).click();

    // 5. Another pack with a reorganized folder: the tombstone gate.
    await openCatalogMenu(/Update pack…/);
    const upd2 = dialog("Update pack");
    const second = await page.locator("#update-pack-select option").nth(2).getAttribute("value");
    await page.locator("#update-pack-select").selectOption(second);
    await upd2.locator("#update-dir").fill("C:\\resources\\game-assets\\Forest Pack 2.0 reorganized");
    await upd2.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[data-testid=update-preflight]");
    await upd2.getByTestId("update-stage").click();
    await page.waitForSelector("[data-testid=update-report]", { timeout: 15000 });
    await sleep(400);
    await scrollDialog("Update pack", "bottom");
    await shot("06-report-gate-blocked");
    await page.locator("[data-blocking][data-code=tombstone_gate] input[type=checkbox]").check();
    await sleep(200);
    await shot("07-report-gate-accepted");
    await upd2.getByTestId("update-apply").click();
    await page.waitForSelector("[data-testid=update-running]");
    await sleep(900);
    await shot("08-applying");
    await page.waitForSelector("[data-testid=update-done]", { timeout: 15000 });
    await sleep(400);
    await shot("09-update-done");
    await upd2.getByTestId("update-done").getByRole("button", { name: "Close", exact: true }).click();

    // 6. Add an older release from a hash listing.
    await openCatalogMenu(/Add pack…/);
    await dialog("Add pack").getByTestId("add-pack-listing-mode").click();
    const lst = dialog("Add an older release from a hash listing");
    await lst.locator("#listing-file").fill("C:\\resources\\okf-v5\\bad-path-index.ndjson");
    await lst.getByTestId("listing-check").click();
    await page.waitForSelector("[data-note=listing_error]");
    await sleep(300);
    await shot("10-listing-format-error");
    await lst.locator("#listing-file").fill("C:\\resources\\okf-v5\\path-index.ndjson");
    await lst.getByTestId("listing-check").click();
    await page.waitForSelector("[data-note=refs_needed]");
    await sleep(300);
    await shot("11-listing-refs-needed");
    await lst.locator("#listing-refs").fill("C:\\resources\\game-assets\\The Complete KayKit Collection v6.1");
    await lst.getByTestId("listing-check").click();
    await page.waitForSelector("[data-note=refs_unmatched]");
    await lst.getByRole("button", { name: "Ignore *.url" }).click();
    await page.waitForFunction(() => !document.querySelector("[data-note=url_files]") && document.querySelector("[aria-label='Pack ID']"));
    await lst.getByLabel("Pack ID").fill("kaykit-complete");
    await lst.getByLabel("Version").fill("5.0.0");
    await lst.getByLabel("License").fill("CC0-1.0");
    await lst.getByLabel("Title").fill("KayKit Complete");
    await sleep(300);
    await shot("12-listing-ready");
    await lst.getByTestId("add-listing-submit").click();
    await page.waitForSelector("[data-job=pack]");
    await sleep(800);
    await shot("13-listing-adding");
    await page.waitForSelector("[data-job=pack]", { state: "detached", timeout: 20000 });
    await sleep(400);

    // 7. Settings > Command line & MCP (found, then not built).
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("menuitem", { name: /Command line & MCP/ }).click();
    await page.waitForSelector("[data-testid=cli-info]");
    await sleep(300);
    await shot("14-cli-mcp");
    await page.goto(`${BASE}/?cli=missing`);
    await page.waitForSelector("[data-asset-id]");
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("menuitem", { name: /Command line & MCP/ }).click();
    await page.waitForSelector("[data-testid=cli-missing]");
    await sleep(300);
    await shot("15-cli-not-built");
  } else {
    const { V1, V2, LISTING } = process.env;
    if (!V1 || !V2 || !LISTING) throw new Error("V1, V2 and LISTING (synthetic) are required with BACKEND=bridge");
    await page.goto(`${BASE}/`);
    await page.waitForSelector("[data-testid=empty-catalog]");
    // Release 1.0 through Add pack (WP-68), no chain to keep it short.
    await page.getByRole("button", { name: "Add pack…" }).first().click();
    const add = dialog("Add pack");
    await add.locator("#add-pack-dir").fill(V1);
    await add.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[aria-label='Pack ID']");
    await add.getByLabel("Pack ID").fill("props");
    await add.getByLabel("Version").fill("1.0");
    await add.getByLabel("Then analyze, render thumbnails and classify").uncheck();
    await add.getByTestId("add-pack-submit").click();
    await page.waitForSelector("[data-asset-id]", { timeout: 60000 });
    await page.waitForSelector("[data-job=pack]", { state: "detached", timeout: 60000 });
    await sleep(800);

    // Update to 2.0 from the second folder.
    await openCatalogMenu(/Packs…/);
    await page.getByTestId("update-props").click();
    const upd = dialog("Update pack");
    await upd.locator("#update-dir").fill(V2);
    await upd.getByRole("button", { name: "Check" }).click();
    await page.waitForSelector("[data-testid=update-preflight]");
    await sleep(300);
    await shot("01-update-preflight");
    await upd.getByTestId("update-stage").click();
    await page.waitForSelector("[data-testid=update-running]");
    await sleep(300);
    await shot("02-staging");
    await page.waitForSelector("[data-testid=update-report]", { timeout: 120000 });
    await sleep(500);
    await shot("03-report");
    await scrollDialog("Update pack", "bottom");
    await shot("04-report-bottom");
    const gate = page.locator("[data-blocking][data-code=tombstone_gate] input[type=checkbox]");
    if (await gate.count()) await gate.first().check();
    await upd.getByTestId("update-apply").click();
    await page.waitForSelector("[data-testid=update-done]", { timeout: 120000 });
    await sleep(800);
    await shot("05-update-done");
    await upd.getByTestId("update-done").getByRole("button", { name: "Close", exact: true }).click();
    await sleep(1200);
    await shot("06-gallery-after-update");

    // An older release from a listing, references from V2.
    await openCatalogMenu(/Add pack…/);
    await dialog("Add pack").getByTestId("add-pack-listing-mode").click();
    const lst = dialog("Add an older release from a hash listing");
    await lst.locator("#listing-file").fill(LISTING);
    await lst.locator("#listing-format").selectOption("hashlist");
    await lst.getByTestId("listing-check").click();
    await page.waitForSelector("[data-testid=listing-preflight]");
    await sleep(300);
    await shot("07-listing-refs-needed");
    await lst.locator("#listing-refs").fill(V2);
    await lst.getByTestId("listing-check").click();
    await page.waitForFunction(() => !document.querySelector("[data-note=refs_needed]") && document.querySelector("[aria-label='Pack ID']"));
    await lst.getByLabel("Pack ID").fill("props-old");
    await lst.getByLabel("Version").fill("0.9");
    await sleep(300);
    await shot("08-listing-ready");
    await lst.getByTestId("add-listing-submit").click();
    await page.waitForFunction(() => !document.querySelector("[data-job=pack]"), null, { timeout: 120000 });
    await sleep(800);
    await openCatalogMenu(/Packs…/);
    await page.waitForSelector("tr[data-pack=props-old]");
    await sleep(300);
    await shot("09-packs-after-listing");
    await dialog("Packs").getByRole("button", { name: "Close" }).last().click();

    // The CLI as the bridge sees it (beside target/<profile>/assetarium-bridge).
    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("menuitem", { name: /Command line & MCP/ }).click();
    await page.waitForSelector("[data-testid=cli-info]");
    await sleep(300);
    await shot("10-cli");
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
