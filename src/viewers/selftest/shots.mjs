// Screenshots of the WP-63 viewers in the real app (Playwright + the system Chrome, SwiftShader for WebGL).
//   node src/viewers/selftest/shots.mjs                       mock backend, starts its own Vite server
//   BACKEND=bridge node src/viewers/selftest/shots.mjs        real catalog through `just bridge`
// Writes docs/evidence/phase4-6/wp-63/[bridge/]*.png (or SHOTS_OUT) and exits non-zero on a console error.
// The bridge queries name the WP-64 bridge catalog (docs/evidence/phase4-6/wp-64/setup-catalog.sh): KayKit
// Knight, and the synthetic pack's sheet, sprite, chime and font. Bridge shots of pack art are commercial:
// point SHOTS_OUT outside the repository.
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

const BRIDGE = process.env.BACKEND === "bridge";
const PORT = BRIDGE ? 1420 : 5163;
const BASE = `http://localhost:${PORT}`;
const OUT = path.resolve(process.env.SHOTS_OUT ?? (BRIDGE ? "docs/evidence/phase4-6/wp-63/bridge" : "docs/evidence/phase4-6/wp-63"));
const Q = BRIDGE
  ? { model: "knight", sheet: "synth_tiles", image: "synth_gem", audio: "synth_chime", font: "synth_font" }
  : { model: "knight", sheet: "dungeon_sheet", image: "grass", audio: "door_creak", font: null };
const CHROME = ["/usr/bin/google-chrome", process.env.CHROME_PATH].find((p) => p && existsSync(p));
const FONT = ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/dejavu/DejaVuSans.ttf"].find(existsSync);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errors = [];

async function server() {
  const child = spawn("npx", ["vite", "--port", String(PORT), "--strictPort", "--mode", BRIDGE ? "bridge" : "mock"], { stdio: "ignore" });
  for (let i = 0; i < 80; i++) {
    try { if ((await fetch(BASE)).ok) return child; } catch { /* not yet */ }
    await sleep(250);
  }
  child.kill();
  throw new Error("vite did not start");
}

await mkdir(OUT, { recursive: true });
const srv = await server();
const browser = await chromium.launch({ executablePath: CHROME, args: ["--no-sandbox", "--use-angle=swiftshader", "--use-gl=angle", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--autoplay-policy=no-user-gesture-required"] });
const ctx = await browser.newContext({ viewport: { width: 1280, height: 860 }, deviceScaleFactor: 1 });
// the mock has no font fixture; serve a system font for it (screenshot harness only)
if (FONT) await ctx.route("**/__fixtures/sample.ttf", (r) => r.fulfill({ body: readFileSync(FONT), contentType: "font/ttf" }));
const page = await ctx.newPage();
page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
// The protocol probes send hostile paths on purpose; their 400/403/404 answers are expected.
let probing = false;
page.on("console", (m) => m.type() === "error" && !(probing && /Failed to load resource: .*\b(400|403|404)\b/.test(m.text())) && errors.push(`console: ${m.text()}`));
const shot = async (name, locator) => {
  await (locator ?? page).screenshot({ path: path.join(OUT, `${name}.png`) });
  console.log("saved", name);
};
const attr = (sel, a) => page.locator(sel).first().getAttribute(a);
const search = async (q) => {
  await page.locator("input[aria-label='Search assets']").fill(q);
  await page.keyboard.press("Enter");
  await sleep(600);
};
const open = async (q, nth = 0) => {
  await search(q);
  await page.locator("[data-asset-id]").nth(nth).click();
  await page.waitForSelector("[data-detail-id]");
  await sleep(900);
};
const viewer = page.locator("[data-viewer-kind]").first();
const waitLoaded = async () => { await page.waitForFunction(() => document.querySelector("[data-viewer='model']")?.getAttribute("data-loading") === "0", null, { timeout: 30000 }); await sleep(300); };

try {
  await page.goto(`${BASE}/${BRIDGE ? "" : "?mock"}`);
  await page.waitForSelector("[data-ready='1'] img", { timeout: 30000 });

  // 3D: rigged model, drag 200 px
  await open(Q.model);
  await waitLoaded();
  const az0 = Number(await attr("[data-viewer='model']", "data-azimuth"));
  await shot("model-rest", viewer);
  const box = await page.locator("[data-viewer='model'] canvas").boundingBox();
  await page.mouse.move(box.x + box.width / 2 - 100, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 100, box.y + box.height / 2, { steps: 10 });
  await page.mouse.up();
  await sleep(300);
  const az1 = Number(await attr("[data-viewer='model']", "data-azimuth"));
  console.log("azimuth", az0, "->", az1);
  await shot("model-dragged-200px", viewer);
  await page.screenshot({ path: path.join(OUT, "app-detail-model.png") });

  // clip: pick the first clip, two frames
  const sel = page.getByLabel("Animation clip");
  const opts = await sel.locator("option").evaluateAll((os) => os.map((o) => [o.value, o.textContent]));
  console.log("clip options", JSON.stringify(opts));
  await sel.selectOption({ index: 1 });
  await sleep(500);
  const t1 = Number(await attr("[data-viewer='model']", "data-clip-time"));
  await shot("model-clip-frame-a", viewer);
  await sleep(450);
  const t2 = Number(await attr("[data-viewer='model']", "data-clip-time"));
  await shot("model-clip-frame-b", viewer);
  console.log("clip time", t1, "->", t2);
  // a clip from a compatible file
  const shared = opts.find(([v]) => v.startsWith("src:"));
  if (shared) { await sel.selectOption(shared[0]); await sleep(700); await shot("model-shared-clip", viewer); }
  await page.getByLabel("Wireframe").click();
  await sleep(200);
  await shot("model-wireframe", viewer);

  // sheet slicer
  await open(Q.sheet);
  await page.waitForSelector("[data-viewer='sheet']");
  await sleep(500);
  const cv = await page.locator("[data-viewer='sheet'] canvas").boundingBox();
  await page.mouse.move(cv.x + cv.width / 2 - 10, cv.y + cv.height / 2 - 10);
  await page.mouse.click(cv.x + cv.width / 2 - 10, cv.y + cv.height / 2 - 10);
  await sleep(700);
  console.log("selected cell", await attr("[data-viewer='sheet']", "data-selected"));
  await page.screenshot({ path: path.join(OUT, "sheet-slicer-detail.png"), clip: { x: 1280 - 340, y: 40, width: 340, height: 520 } });

  // image zoomed with pixel grid
  await open(Q.image);
  await page.waitForSelector("[data-viewer='image']");
  await sleep(400);
  for (let i = 0; i < 2; i++) await page.getByLabel("Zoom in").click();
  await sleep(300);
  const ic = await page.locator("[data-viewer='image'] canvas").boundingBox();
  await page.mouse.move(ic.x + ic.width / 2, ic.y + ic.height / 2);
  await sleep(200);
  console.log("image zoom", await attr("[data-viewer='image']", "data-zoom"));
  await shot("image-zoomed-pixel-grid", viewer);

  // audio
  await open(Q.audio);
  await page.waitForSelector("[data-viewer='audio']");
  await sleep(900);
  await page.getByLabel("Play", { exact: true }).click();
  await sleep(700);
  console.log("audio time", await attr("[data-viewer='audio']", "data-time"), await page.getByTestId("audio-meta").innerText());
  await shot("audio-player-waveform", viewer);

  // font (mock serves a system font through a route; the bridge catalog has a font asset)
  if (BRIDGE && Q.font) {
    await open(Q.font);
    await page.waitForSelector("[data-viewer='font'][data-family^='asset-font']", { timeout: 10000 });
    await sleep(300);
    await shot("font-sample", page.locator("[data-viewer-kind='font']"));
  }
  if (!BRIDGE) {
    await page.goto(`${BASE}/?mock#/selftest/font-demo`);
    await page.reload();
    await page.waitForSelector("[data-viewer='font'][data-family^='asset-font']", { timeout: 10000 });
    await sleep(300);
    await shot("font-sample", page.locator("[data-viewer-kind='font']"));
  }

  // protocol self-test page
  probing = true;
  await page.goto(`${BASE}/${BRIDGE ? "" : "?mock"}#/selftest`);
  await page.reload();
  await page.waitForFunction(() => document.querySelector("[data-selftest]")?.getAttribute("data-selftest") !== "running" && window.__selftestResult, null, { timeout: 90000 });
  const result = await page.evaluate(() => window.__selftestResult);
  await writeFile(path.join(OUT, "selftest-result.json"), JSON.stringify(result, null, 2));
  console.log(JSON.stringify(result.summary), result.checks.map((c) => `${c.status}: ${c.name} - ${c.detail}`).join("\n"));
  await page.screenshot({ path: path.join(OUT, "selftest-page.png") });
} catch (e) {
  errors.push(`script: ${e.stack || e}`);
}
await browser.close();
srv.kill();
if (errors.length) { console.error(errors.join("\n")); process.exit(1); }
