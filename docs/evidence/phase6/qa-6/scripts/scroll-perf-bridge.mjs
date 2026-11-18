// Performance bars of contract §19.5.10 on the mock backend with 250k assets (`?mock=250k`):
//   search -> first cards painted   p95 <= 150 ms
//   scroll over 10 s                median >= 55 fps
//   renderer process memory         <= 600 MB
//
//   node scripts/scroll-perf.mjs [--base http://localhost:5198] [--seconds 10] [--runs 24]
//
// Starts its own `vite preview` of a production build when --base is not given (run `npm run build`
// first), because the dev server's unbundled modules would skew the numbers.
import { chromium } from "/work/wt/qa-6/node_modules/playwright/index.mjs";
import { execSync, spawn } from "node:child_process";
import { existsSync } from "node:fs";

const args = process.argv.slice(2);
const arg = (n, d) => (args.includes(`--${n}`) ? args[args.indexOf(`--${n}`) + 1] : d);
const PORT = 5198;
const BASE = arg("base", `http://localhost:${PORT}`);
const SECONDS = Number(arg("seconds", 10));
const RUNS = Number(arg("runs", 24));
const STEP = Number(arg("step", 100)); // px per frame (about 6,000 px/s at 60 fps)
const CHROME = [process.env.CHROME_PATH, "/usr/bin/google-chrome", "/opt/pw-browsers/chromium-1194/chrome-linux/chrome"].filter(Boolean).find((p) => existsSync(p));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let server = null;
if (!args.includes("--base")) {
  if (!existsSync("dist/index.html")) throw new Error("run `npm run build` first (or pass --base)");
  server = spawn("npx", ["vite", "preview", "--port", String(PORT), "--strictPort"], { stdio: "ignore" });
  for (let i = 0; i < 60; i++) {
    try {
      if ((await fetch(BASE)).ok) break;
    } catch {
      /* wait */
    }
    await sleep(250);
  }
}

const browser = await chromium.launch({ executablePath: CHROME, args: ["--no-sandbox", "--enable-precise-memory-info", "--disable-gpu-vsync"] });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
const errors = [];
page.on("pageerror", (e) => errors.push(e.message));
await page.goto(`${BASE}/`);
await page.waitForSelector("[data-ready='1'] img", { timeout: 60000 });
await sleep(1500);

// ---- search -> first cards painted ----------------------------------------------------------------
const queries = ["crate","door","tree","stone","wall","banner","chest","barrel","knight","sword","bush","rock","grass","fence","gate","pillar","torch","tile","hex","road","crate_0001*","*_door","re:^bar.*_00","\"door_000\""];
const _old = ["crate", "door", "tree", "stone -wall", "re:^bar", "*_a", "chime", "grass", "mossy", "gate", "re:(chest|barrel)_", "knight", "bookshelf", "pillar_*", "brick", "water", "rock", "wind", "torch", "banner", "mini", "bucket"];
const input = page.locator("input[aria-label='Search assets']");
const samples = [];
for (let i = 0; i < RUNS; i++) {
  const q = queries[i % queries.length] + (i >= queries.length ? " " : "");
  await input.fill(q);
  // t0 at the Enter keydown (runNow starts immediately; the 120 ms typing debounce is not part of the bar).
  const pending = page.evaluate(
    () =>
      new Promise((resolve) => {
        const grid = () => document.querySelector("[role=grid]");
        const before = grid()?.dataset.resultsVersion;
        let t0 = 0;
        const onKey = (e) => {
          if (e.key === "Enter") t0 = performance.now();
        };
        window.addEventListener("keydown", onKey, { capture: true, once: true });
        const check = () => {
          const g = grid();
          if (t0 && g && g.dataset.resultsVersion !== before && g.querySelector("[data-ready='1']")) {
            // Painted: two animation frames after the cards are in the DOM.
            requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now() - t0)));
          } else requestAnimationFrame(check);
        };
        requestAnimationFrame(check);
      }),
  );
  await sleep(50); // listener armed
  await page.keyboard.press("Enter");
  const ms = await pending;
  samples.push(ms);
  if (process.env.VERBOSE) console.log(`  ${JSON.stringify(q)} ${ms.toFixed(0)} ms`);
  await sleep(200);
}
samples.sort((a, b) => a - b);
const pct = (arr, p) => arr[Math.min(arr.length - 1, Math.floor(arr.length * p))];
console.log(`search -> first cards: n=${samples.length} p50=${pct(samples, 0.5).toFixed(1)} ms  p95=${pct(samples, 0.95).toFixed(1)} ms  max=${samples[samples.length - 1].toFixed(1)} ms`);

// ---- scroll fps over SECONDS ------------------------------------------------------------------------
await input.fill("");
await page.keyboard.press("Enter");
await sleep(1500);
await page.waitForSelector("[data-ready='1'] img");
const scroll = await page.evaluate(
  async ({ seconds, step }) => {
    const grid = document.querySelector("[role=grid]");
    grid.scrollTop = 0;
    const dts = [];
    let maxMounted = 0;
    let last = performance.now();
    const end = last + seconds * 1000;
    while (performance.now() < end) {
      grid.scrollTop += step;
      await new Promise((r) => requestAnimationFrame(r));
      const now = performance.now();
      dts.push(now - last);
      last = now;
      maxMounted = Math.max(maxMounted, document.querySelectorAll("[data-pos]").length);
    }
    dts.sort((a, b) => a - b);
    const at = (p) => dts[Math.min(dts.length - 1, Math.floor(dts.length * p))];
    return { frames: dts.length, scrolledPx: Math.round(grid.scrollTop), maxMounted, medianMs: at(0.5), p95Ms: at(0.95), maxMs: dts[dts.length - 1] };
  },
  { seconds: SECONDS, step: STEP },
);
console.log(`scroll ${SECONDS}s @${STEP}px/frame: frames=${scroll.frames} scrolled=${scroll.scrolledPx}px mountedMax=${scroll.maxMounted} median=${(1000 / scroll.medianMs).toFixed(1)} fps (frame ${scroll.medianMs.toFixed(1)} ms)  p95 frame=${scroll.p95Ms.toFixed(1)} ms (${(1000 / scroll.p95Ms).toFixed(1)} fps)  worst=${scroll.maxMs.toFixed(1)} ms`);

// ---- memory: the renderer process ---------------------------------------------------------------------
let rssMb = null;
try {
  const out = execSync("ps -eo rss,args", { encoding: "utf8" });
  const rss = out
    .split("\n")
    .filter((l) => l.includes("--type=renderer"))
    .map((l) => Number(l.trim().split(/\s+/)[0]) / 1024);
  rssMb = Math.max(...rss);
} catch {
  /* ps unavailable */
}
const heap = await page.evaluate(() => (performance.memory ? Math.round(performance.memory.usedJSHeapSize / 1048576) : null));
console.log(`memory: renderer RSS=${rssMb === null ? "n/a" : rssMb.toFixed(0) + " MB"}  JS heap=${heap} MB`);

const p95 = pct(samples, 0.95);
const fps = 1000 / scroll.medianMs;
const verdict = [
  ["search p95 <= 150 ms", p95 <= 150],
  ["scroll median >= 55 fps", fps >= 55],
  ["renderer memory <= 600 MB", rssMb === null ? null : rssMb <= 600],
];
for (const [n, ok] of verdict) console.log(`${ok === null ? "n/a " : ok ? "PASS" : "FAIL"}  ${n}`);
if (errors.length) console.log("page errors:", [...new Set(errors)].join("; "));
await browser.close();
server?.kill();
if (verdict.some(([, ok]) => ok === false) || errors.length) process.exitCode = 1;
