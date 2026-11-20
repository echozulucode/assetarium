// WP-71U screenshots: the rig block in the detail panel, the related list's rig mode, the clip
// picker's compatible clips, Packs → Edit… (license), and the detected license in Add pack and
// Update pack. Playwright + system Chrome, Iconarium's pattern (scripts/screenshots.mjs), as
// WP-69's shots.mjs. Mock backend only for now; the bridge run follows after WP-71C merges.
//
//   node docs/evidence/phase6/wp-71-72/ui/shots.mjs      mock backend (starts Vite --mode mock)
//
// PNGs go next to this script (mock-*.png). Exits non-zero on a page or console error.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const OUT = path.dirname(fileURLToPath(import.meta.url));
const PORT = 5271;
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
const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
const page = await ctx.newPage();
page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
page.on("console", (m) => {
  if (m.type() === "error") errors.push(`console: ${m.text()}`);
});
const shot = async (name) => {
  await page.screenshot({ path: path.join(OUT, `mock-${name}.png`) });
  console.log("saved", `mock-${name}`);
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
  await page.goto(`${BASE}/`);
  await page.waitForSelector("[data-asset-id]");

  // 1. Detail panel: a model on the 21-joint rig (the Mannequin_Medium case): compatible with
  //    the 23-joint animation rig, missing handslot.l and handslot.r.
  await page.locator("input[aria-label='Search assets']").fill("farmer_broken_a");
  await sleep(600);
  await page.locator("[data-asset-id]").first().click();
  await page.waitForSelector("[data-testid=rig-block] [data-relation=compatible]");
  await page.waitForSelector("[data-viewer=model][data-loading='0']", { timeout: 15000 }).catch(() => {});
  await page.locator("[data-testid=rig-block]").evaluate((el) => el.scrollIntoView({ block: "center" }));
  await sleep(500);
  await shot("01-detail-rig-compatible");

  // 2. The same rig from the other side: a model on the 23-joint rig (missing on that rig).
  await page.locator("input[aria-label='Search assets']").fill("knight");
  await sleep(600);
  await page.locator("[data-asset-id]").first().click();
  await page.waitForSelector("[data-testid=rig-block] [data-relation=compatible] [data-testid=missing-there]");
  await page.locator("[data-testid=rig-block]").evaluate((el) => el.scrollIntoView({ block: "center" }));
  await sleep(400);
  await shot("02-detail-rig-other-side");

  // 3. Related, rig mode (back on the 21-joint model).
  await page.locator("input[aria-label='Search assets']").fill("farmer_broken_a");
  await sleep(600);
  await page.locator("[data-asset-id]").first().click();
  await page.waitForSelector("[data-testid=rig-block]");
  await page.getByRole("radio", { name: "Rig" }).click();
  await page.waitForSelector("[data-related-mode=rig] [data-testid=related-missing]");
  await page.locator("[data-related-mode=rig]").evaluate((el) => el.scrollIntoView({ block: "end" }));
  await sleep(400);
  await shot("03-related-rig-mode");

  // 4. Clip picker: a compatible clip chosen (the option text and the notice).
  await page.locator("[data-testid=rig-block]").evaluate((el) => el.closest(".scroll-quiet").scrollTo(0, 0));
  const picker = page.locator("select[aria-label='Animation clip']");
  await picker.waitFor({ timeout: 15000 });
  const compatValue = await picker.locator("optgroup[label='Compatible rig'] option").first().getAttribute("value");
  await picker.selectOption(compatValue);
  await page.waitForSelector("[data-testid=clip-missing]", { timeout: 15000 });
  await sleep(800);
  await shot("04-clip-picker-compatible");
  const options = await picker.locator("option").allTextContents();
  console.log("clip options:", JSON.stringify(options));

  // 5. Stage an update of the first pack, so Edit… can show the "stage again" warning.
  await openCatalogMenu(/Packs…/);
  await page.waitForSelector("tr[data-pack]");
  const first = await page.locator("tr[data-pack]").first().getAttribute("data-pack");
  await page.getByTestId(`update-${first}`).click();
  const upd = dialog("Update pack");
  await upd.locator("#update-dir").fill("C:\\resources\\game-assets\\Dungeon Kit v2.0");
  await upd.getByRole("button", { name: "Check" }).click();
  await page.waitForSelector("[data-testid=update-preflight]");
  await upd.getByTestId("update-stage").click();
  await page.waitForSelector("[data-testid=update-report]", { timeout: 15000 });
  await upd.getByTestId("update-report").getByRole("button", { name: "Close", exact: true }).click();

  // 6. Packs → Edit…: the recorded license and the detection.
  await openCatalogMenu(/Packs…/);
  await page.waitForSelector("tr[data-pack]");
  await sleep(300);
  await shot("05-packs-license-column");
  await page.getByTestId(`edit-${first}`).click();
  await page.waitForSelector("[data-testid=license-edit]");
  await sleep(300);
  await shot("06-packs-edit-license");
  const ed = dialog("Pack license");
  await ed.getByLabel("License", { exact: true }).fill("CC-BY-4.0");
  await ed.getByTestId("license-save").click();
  await page.waitForSelector("[data-testid=license-result]");
  await sleep(300);
  await shot("07-packs-edit-saved-stage-again");
  await ed.getByTestId("license-done").click();
  await page.waitForSelector("tr[data-pack]");
  await page.keyboard.press("Escape");

  // 7. Add pack: a KayKit folder with License.txt (CC0 1.0 wording).
  await openCatalogMenu(/Add pack…/);
  const add = dialog("Add pack");
  await add.locator("#add-pack-dir").fill("C:\\resources\\game-assets\\The Complete KayKit Collection v6.1");
  await add.getByRole("button", { name: "Check" }).click();
  await page.waitForSelector("[data-testid=license-detected]");
  await page.locator("[data-testid=add-pack-license]").evaluate((el) => el.scrollIntoView({ block: "center" }));
  await sleep(300);
  await shot("08-add-pack-detected-license");

  // 8. Add pack: licence files that disagree (nothing pre-filled).
  await add.locator("#add-pack-dir").fill("C:\\resources\\game-assets\\Mixed License Pack 1.0");
  await add.getByRole("button", { name: "Check" }).click();
  await page.waitForSelector("[data-testid=license-ambiguous]");
  await page.locator("[data-testid=add-pack-license]").evaluate((el) => el.scrollIntoView({ block: "center" }));
  await sleep(300);
  await shot("09-add-pack-ambiguous-license");
  await page.keyboard.press("Escape");

  // 9. Update pack: a release folder whose licence differs from the recorded one.
  await openCatalogMenu(/Update pack…/);
  const upd2 = dialog("Update pack");
  const second = await page.locator("#update-pack-select option").nth(2).getAttribute("value");
  await page.locator("#update-pack-select").selectOption(second);
  await upd2.locator("#update-dir").fill("C:\\resources\\game-assets\\Forest Pack 2.0 cc-by");
  await upd2.getByRole("button", { name: "Check" }).click();
  await page.waitForSelector("[data-testid=update-license]");
  await sleep(300);
  await shot("10-update-detected-license");
  await upd2.getByTestId("update-stage").click();
  await page.waitForSelector("[data-testid=update-report]", { timeout: 15000 });
  await scrollDialog("Update pack", "bottom");
  await shot("11-update-report-license");
} finally {
  await browser.close();
  server?.kill();
}

if (errors.length) {
  console.error(errors.join("\n"));
  process.exit(1);
}
