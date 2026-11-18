import { chromium } from "/work/wt/qa-6/node_modules/playwright/index.mjs";
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const b = await chromium.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox","--enable-precise-memory-info"] });
const p = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
await p.goto("http://localhost:1422/"); await p.waitForSelector("[data-ready='1']"); await sleep(1500);
for (const q of ["banner","barrel","sword","gate"]) {
  await p.evaluate(()=>performance.clearResourceTimings());
  const t=await p.evaluate(async(q)=>{const i=document.querySelector("input[aria-label='Search assets']");const s=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set;const t0=performance.now();s.call(i,q);i.dispatchEvent(new Event("input",{bubbles:true}));i.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true}));
    await new Promise(res=>{const g=()=>document.querySelector("[role=grid] [data-ready='1']"); const prev=document.querySelector("[role=grid]").dataset.resultsVersion; const tick=()=>{if(document.querySelector("[role=grid]").dataset.resultsVersion!==prev&&g())requestAnimationFrame(()=>requestAnimationFrame(res));else requestAnimationFrame(tick)};tick();}); return performance.now()-t0;},q);
  await sleep(500);
  const r=await p.evaluate(()=>performance.getEntriesByType("resource").filter(e=>e.name.includes("/api/")).map(e=>`${e.name.split("/api/")[1]} start=${e.startTime.toFixed(0)} dur=${e.duration.toFixed(0)}`));
  console.log(q, t.toFixed(0)+"ms", r.join(" | "));
}
await b.close();
