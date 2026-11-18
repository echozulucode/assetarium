// WP-64 bridge run: screenshots of the real UI on a real catalog through the dev bridge, the
// `wp64_import_dialog` acceptance (import 3 assets from the dialog, then `sync --check`), and
// search-to-first-cards / memory numbers (contract §19.13).
//
//   source /tmp/wp64/env.sh; assetarium-bridge --allow-writes &   npx vite --port 1420 --mode bridge &
//   node docs/evidence/phase4-6/wp-64/bridge-shots.mjs --private /work/wp64-shots --cli <assetarium-cli> --project /tmp/wp64/godot-demo
//
// Screenshots that show only the UI chrome or synthetic content go to docs/evidence/phase4-6/wp-64/;
// anything that shows pack art (commercial) goes to --private, outside the repository.
import { chromium } from "playwright";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const arg = (n, d) => (args.indexOf(`--${n}`) >= 0 ? args[args.indexOf(`--${n}`) + 1] : d);
const BASE = arg("base", "http://localhost:1420");
const PUB = path.dirname(fileURLToPath(import.meta.url));
const PRIV = path.resolve(arg("private", "/work/wp64-shots"));
const CLI = arg("cli", "assetarium-cli");
const PROJECT = arg("project", "/tmp/wp64/godot-demo");
const FROM = arg("from", "start"); // "import": skip to the import dialog (re-runs after a tag edit)
const CHROME = [process.env.CHROME_PATH, "/usr/bin/google-chrome"].filter(Boolean).find((p) => existsSync(p));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errors = [];
const report = {};

await mkdir(PRIV, { recursive: true });
const browser = await chromium.launch({ executablePath: CHROME, args: ["--no-sandbox", "--use-angle=swiftshader", "--use-gl=angle", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist", "--autoplay-policy=no-user-gesture-required", "--enable-precise-memory-info"] });
const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
const page = await ctx.newPage();
page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
page.on("console", (m) => m.type() === "error" && !/501|Not Implemented/.test(m.text()) && errors.push(`console: ${m.text()}`));

const pub = async (name, target = page, opts = {}) => {
  await target.screenshot({ path: path.join(PUB, `${name}.png`), ...opts });
  console.log("saved (repo)", name);
};
const priv = async (name, target = page, opts = {}) => {
  await target.screenshot({ path: path.join(PRIV, `${name}.png`), ...opts });
  console.log("saved (private)", name);
};
const search = async (q) => {
  await page.locator("input[aria-label='Search assets']").fill(q);
  await page.keyboard.press("Enter");
  await sleep(700);
};
const open = async (q, name) => {
  await search(q);
  const card = name ? page.locator("[data-asset-id]", { hasText: name }).first() : page.locator("[data-asset-id]").first();
  await card.click();
  await page.waitForSelector("[data-detail-id]");
  await sleep(1000);
};
const detail = page.locator("aside[aria-label='Details']");
const viewer = page.locator("[data-viewer-kind]").first();
const modelLoaded = () => page.waitForFunction(() => document.querySelector("[data-viewer='model']")?.getAttribute("data-loading") === "0", null, { timeout: 60000 });

try {
  // ---- first paint after start (warm index): navigation -> first thumbnail painted
  const t0 = Date.now();
  await page.goto(BASE);
  await page.waitForSelector("[data-ready='1'] img", { timeout: 30000 });
  await page.waitForFunction(() => [...document.querySelectorAll("[data-ready='1'] img")].some((i) => i.complete && i.naturalWidth > 0));
  report.firstPaintMs = Date.now() - t0;
  await sleep(1500);

  if (FROM === "start") {
  // ---- 1. gallery with real thumbnails and category facets
  await priv("01-gallery-thumbnails-facets");
  await pub("01-facets-panel-categories", page.locator("aside[aria-label='Filters']"));

  // ---- search -> first cards (p50/p95 over 30 queries)
  const queries = ["knight", "crate", "tree", "barrel", "chair", "sword", "rock", "car", "wall", "tile", "door", "skeleton", "hex", "road", "table"];
  const times = [];
  for (let i = 0; i < 30; i++) {
    const q = queries[i % queries.length] + (i >= queries.length ? "*" : "");
    const ms = await page.evaluate(async (q) => {
      const input = document.querySelector("input[aria-label='Search assets']");
      const before = [...document.querySelectorAll("[data-asset-id]")].map((e) => e.getAttribute("data-asset-id")).join();
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      const t = performance.now();
      setter.call(input, q);
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      return await new Promise((res) => {
        const tick = () => {
          const now = [...document.querySelectorAll("[data-ready='1']")].map((e) => e.getAttribute("data-asset-id")).join();
          const none = document.body.innerText.includes("No assets match");
          if ((now && now !== before) || none || performance.now() - t > 3000) requestAnimationFrame(() => res(performance.now() - t));
          else requestAnimationFrame(tick);
        };
        tick();
      });
    }, q);
    times.push(ms);
    await sleep(150);
  }
  times.sort((a, b) => a - b);
  report.searchToFirstCards = { n: times.length, p50: Math.round(times[Math.floor(times.length * 0.5)]), p95: Math.round(times[Math.floor(times.length * 0.95) - 1]), max: Math.round(times[times.length - 1]) };

  // ---- 2. Knight in the 3D viewer after a 200 px drag
  await open("knight", "Knight");
  await modelLoaded();
  await sleep(500);
  const az0 = Number(await page.locator("[data-viewer='model']").getAttribute("data-azimuth"));
  const box = await page.locator("[data-viewer='model'] canvas").boundingBox();
  await page.mouse.move(box.x + box.width / 2 - 100, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + box.width / 2 + 100, box.y + box.height / 2, { steps: 10 });
  await page.mouse.up();
  await sleep(400);
  const az1 = Number(await page.locator("[data-viewer='model']").getAttribute("data-azimuth"));
  report.knightDrag = { az0, az1 };
  await priv("02-knight-dragged", viewer);
  await priv("02b-knight-detail-full");

  // ---- 3. a clip from a compatible rig file playing
  const sel = page.getByLabel("Animation clip");
  const opts = await sel.locator("option").evaluateAll((os) => os.map((o) => [o.value, o.textContent]));
  report.clipOptions = opts.length;
  const shared = opts.find(([v]) => v.startsWith("src:"));
  report.sharedClip = shared?.[1] ?? null;
  if (shared) {
    await sel.selectOption(shared[0]);
    await sleep(800);
    const ta = Number(await page.locator("[data-viewer='model']").getAttribute("data-clip-time"));
    await sleep(500);
    const tb = Number(await page.locator("[data-viewer='model']").getAttribute("data-clip-time"));
    report.sharedClipTime = [ta, tb];
    await priv("03-knight-shared-clip", viewer);
  }

  // ---- 9. related (rig) list for the character
  await page.locator("[role=radio]", { hasText: "Rig" }).click();
  await page.waitForFunction(() => document.querySelector("[data-related-mode='rig']") && Number(document.querySelector("[data-related-mode='rig']").getAttribute("data-related-count")) > 0, null, { timeout: 15000 }).catch(() => {});
  await sleep(400);
  report.relatedRig = await page.locator("[data-related-mode='rig'] li").allInnerTexts();
  await pub("09-related-rig-list", page.locator("[data-related-mode]"));
  await page.locator("[role=radio]", { hasText: "Family" }).click();
  await sleep(300);

  // ---- 4. image (synthetic sprite) and sheet (synthetic)
  await open("synth_gem", "synth_gem");
  await page.waitForSelector("[data-viewer='image']", { timeout: 15000 });
  await sleep(500);
  for (let i = 0; i < 2; i++) await page.getByLabel("Zoom in").click().catch(() => {});
  await sleep(300);
  await pub("04-image-viewer-synthetic", viewer);
  await open("synth_tiles", "synth_tiles");
  await page.waitForSelector("[data-viewer='sheet'],[data-viewer='image']", { timeout: 15000 });
  await sleep(600);
  await pub("04b-sheet-slicer-synthetic", detail);

  // ---- 5. audio (synthetic chime)
  await open("synth_chime", "synth_chime");
  await page.waitForSelector("[data-viewer='audio']", { timeout: 15000 });
  await sleep(800);
  await page.getByLabel("Play", { exact: true }).click();
  await sleep(700);
  report.audio = { time: await page.locator("[data-viewer='audio']").getAttribute("data-time"), meta: await page.getByTestId("audio-meta").innerText().catch(() => null) };
  await pub("05-audio-player-synthetic", viewer);

  // ---- 6. tag editor: a category that is provisional (un-audited LLM label) and its tags
  await open("ammo_crate", "ammo_crate");
  await page.waitForSelector("[data-tag-editor]");
  report.provisionalCategory = await page.locator("[data-tag-editor] span[data-provisional='1']", { hasText: "container" }).count();
  await pub("06a-tag-editor-provisional-category", page.locator("[data-tag-editor]"));

  // ---- 6. tag editor: provisional LLM and rules labels marked, then an edit
  await open("balloon", "balloon");
  await page.waitForSelector("[data-tag-editor]");
  report.provisionalMarks = await page.locator("[data-tag-editor] [data-provisional='1']").count();
  await priv("06-tag-editor-provisional-full");
  await pub("06-tag-editor-provisional", page.locator("[data-tag-editor]"));
  await page.locator("[data-tag-editor] button", { hasText: "Edit" }).click();
  await page.getByLabel("Add tag").fill("party prop");
  await page.keyboard.press("Enter");
  await page.getByLabel("Category").selectOption("prop");
  await sleep(200);
  await pub("06b-tag-editor-editing", page.locator("[data-tag-editor]"));
  // invalid tag is refused by the backend (all or nothing) - shown inline
  await page.locator("[data-tag-editor] button", { hasText: "Save" }).click();
  await page.waitForSelector("[data-tag-editor='view']", { timeout: 15000 });
  await page.waitForFunction(() => document.querySelector("[data-tag-editor] [data-tag='party-prop']"), null, { timeout: 15000 });
  await sleep(500);
  report.tagAfterSave = await page.locator("[data-tag-editor]").innerText();
  await pub("06c-tag-editor-saved", page.locator("[data-tag-editor]"));

  }

  // ---- 7. import dialog: 3 assets into the registered Godot project (wp64_import_dialog)
  await search("crate");
  const cards = page.locator("[data-ready='1']");
  await cards.nth(0).click();
  await cards.nth(1).click({ modifiers: ["Control"] });
  await cards.nth(2).click({ modifiers: ["Control"] });
  await sleep(400);
  await page.locator("[role=toolbar][aria-label='Selection actions'] button", { hasText: "Import" }).click();
  await page.waitForSelector("[data-import-dialog='open'] input[type=radio]:checked", { timeout: 15000 });
  await sleep(300);
  await pub("07-import-dialog", page.locator("[role=dialog]"));
  await page.getByRole("dialog").getByRole("button", { name: "Import", exact: true }).click();
  await page.waitForSelector("[data-import-dialog='done']", { timeout: 30000 });
  await sleep(300);
  report.importResult = await page.getByTestId("import-result").innerText();
  await pub("07b-import-dialog-result", page.locator("[role=dialog]"));
  await page.getByRole("dialog").getByRole("button", { name: "Close", exact: true }).last().click();
  let sync;
  try {
    sync = { exit: 0, out: execFileSync(CLI, ["sync", "--check"], { cwd: PROJECT, encoding: "utf8" }) };
  } catch (e) {
    sync = { exit: e.status, out: String(e.stdout) + String(e.stderr) };
  }
  report.syncCheck = sync;

  // ---- 8. jobs: start analyze from the Jobs menu, progress in the status bar
  await page.keyboard.press("Escape");
  await page.locator("button[aria-label='Jobs']").click();
  await sleep(300);
  await pub("08a-jobs-menu", page, { clip: { x: 1440 - 420, y: 900 - 260, width: 420, height: 260 } });
  await page.getByRole("menuitem", { name: /Render thumbnails/ }).click();
  await page.waitForSelector("footer [data-job]", { timeout: 15000 }).catch(() => {});
  await sleep(150);
  await pub("08-jobs-progress-statusbar", page.locator("footer"));
  report.jobSeen = await page.locator("footer [data-job]").count();
  await page.waitForFunction(() => !document.querySelector("footer [data-job]"), null, { timeout: 120000 }).catch(() => {});
  await pub("08b-jobs-done-statusbar", page.locator("footer"));

  // ---- memory of the renderer (JS heap + process RSS)
  const heap = await page.evaluate(() => performance.memory?.usedJSHeapSize ?? null);
  report.jsHeapMB = heap ? Math.round(heap / 1048576) : null;
  try {
    const ps = execFileSync("ps", ["-eo", "rss,args"], { encoding: "utf8" })
      .split("\n")
      .filter((l) => l.includes("--type=renderer"))
      .map((l) => Number(l.trim().split(/\s+/)[0]));
    report.rendererRssMB = Math.round(Math.max(...ps) / 1024);
  } catch {
    report.rendererRssMB = null;
  }
} catch (e) {
  errors.push(`script: ${e.stack || e}`);
  await page.screenshot({ path: path.join(PRIV, "zz-failure.png") }).catch(() => {});
}
await writeFile(path.join(PUB, FROM === "start" ? "bridge-run.json" : `bridge-run-from-${FROM}.json`), JSON.stringify({ ...report, errors }, null, 2));
console.log(JSON.stringify(report, null, 2));
await browser.close();
if (errors.length) {
  console.error(errors.join("\n"));
  process.exit(1);
}
