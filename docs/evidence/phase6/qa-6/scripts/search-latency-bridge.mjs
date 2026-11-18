// search -> first cards painted (Enter keydown -> 2 rAF after new results' cards are in the DOM) over N queries.
//   node search-latency-bridge.mjs BASE "q1,q2,..." [N]   BASE = the bridge-mode UI (vite preview of a --mode bridge build)
import { chromium } from "/work/wt/qa-6/node_modules/playwright/index.mjs";
const [BASE, qs, N] = [process.argv[2], process.argv[3].split(","), Number(process.argv[4] ?? 30)];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const b = await chromium.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox", "--enable-precise-memory-info"] });
const p = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
await p.goto(BASE); await p.waitForSelector("[data-ready='1'] img"); await sleep(1500);
if (process.env.CLOSE_DETAIL) { await p.getByLabel("Close details").click().catch(() => {}); await sleep(500); }
const ts = [];
for (let i = 0; i < N; i++) {
  const q = qs[i % qs.length] + (i >= qs.length ? "*" : "");
  const ms = await p.evaluate(async (q) => {
    const input = document.querySelector("input[aria-label='Search assets']");
    const grid = document.querySelector("[role=grid]");
    const before = grid?.dataset.resultsVersion;
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    const t = performance.now();
    set.call(input, q); input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    return await new Promise((res) => {
      const tick = () => {
        const g = document.querySelector("[role=grid]");
        const painted = g && g.dataset.resultsVersion !== before && g.querySelector("[data-ready='1']");
        const none = document.body.innerText.includes(`No assets match “${q}”`);
        if (painted || none) requestAnimationFrame(() => requestAnimationFrame(() => res(performance.now() - t)));
        else if (performance.now() - t > 5000) res(-1); else requestAnimationFrame(tick);
      };
      tick();
    });
  }, q);
  ts.push(ms); if (process.env.VERBOSE) console.log(JSON.stringify(q), Math.round(ms)); await sleep(250);
}
const ok = ts.filter((x) => x >= 0).sort((a, c) => a - c);
const pct = (q) => ok[Math.min(ok.length - 1, Math.floor(ok.length * q))];
const rss = (await import("node:child_process")).execSync("ps -eo rss,args").toString().split("\n").filter((l) => l.includes("--type=renderer")).map((l) => Number(l.trim().split(/\s+/)[0]) / 1024);
console.log(JSON.stringify({ base: BASE, n: ts.length, timeouts: ts.length - ok.length, p50: +pct(0.5).toFixed(1), p95: +pct(0.95).toFixed(1), max: +ok[ok.length - 1].toFixed(1), rendererRssMB: Math.round(Math.max(...rss)) }));
await b.close();
