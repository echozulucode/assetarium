import { chromium } from "/work/wt/qa-6/node_modules/playwright/index.mjs";
import { execFileSync } from "node:child_process";
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const BASE="http://localhost:1422/", API="http://127.0.0.1:1432/api/";
const CLI="/work/target-qa6/release/assetarium-cli";
const env={...process.env,XDG_DATA_HOME:"/tmp/qa6big/xdg",ASSETARIUM_CATALOG:"/tmp/qa6big/catalog",ASSETARIUM_INDEX:"/tmp/qa6big/data/index.sqlite3",ASSETARIUM_ROOTS:"/tmp/qa6big/data/roots.toml"};
const b = await chromium.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox"] });
const p = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
const errs=[]; p.on("pageerror",e=>errs.push("pageerror "+e.message.slice(0,160))); p.on("console",m=>m.type()==="error"&&errs.push(m.text().slice(0,160)));
const out={};
await p.goto(BASE); await p.waitForSelector("[data-ready='1']"); await sleep(1200);

// ---- 1. rapid typing; older requests answered LATE (delay shorter queries) to provoke stale results
let n=0; await p.route("**/api/search", async route=>{ const q=JSON.parse(route.request().postData()||"{}").q?.query??""; await sleep(Math.max(0,(8-q.length))*120); route.continue(); });
await p.route("**/api/get_cards", async route=>{ await sleep(Math.random()*150); route.continue(); });
const input=p.locator("input[aria-label='Search assets']"); await input.click();
const final="stone_0012"; for(const ch of final){ await p.keyboard.type(ch,{delay:0}); await sleep(25); }
await sleep(3500);
const names=await p.locator("[data-ready='1'] ").evaluateAll(els=>els.map(e=>e.getAttribute("title")?.split("\n")[0]??""));
const status=await p.locator("footer").innerText();
const truth=await (await fetch(API+"search",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({q:{query:final,filters:{}}})})).arrayBuffer(); const total=new DataView(truth).getUint32(0,true);
out.rapidTyping={final,cardsShown:names.length,allMatchFinal:names.every(x=>x.startsWith("stone_0012")||x.includes("stone")&&x.includes("0012")),sample:names.slice(0,3),statusBar:status.split("\n")[0],serverTotal:total};
await p.unroute("**/api/search"); await p.unroute("**/api/get_cards");

// ---- 2. catalog changed underneath while scrolling
await input.fill(""); await p.keyboard.press("Enter"); await sleep(1500);
const grid=p.locator("[role=grid]");
await grid.evaluate(g=>{g.scrollTop=300000});
await sleep(800);
const anchorBefore=await p.locator("[data-ready='1']").first().getAttribute("data-asset-id");
const genBefore=JSON.parse(await (await fetch(API+"get_app_state",{method:"POST",headers:{"content-type":"application/json"},body:"{}"})).text()).catalog.generation;
// keep scrolling while the CLI bumps the generation twice
const scrolling=p.evaluate(async()=>{const g=document.querySelector("[role=grid]");const t=performance.now();while(performance.now()-t<9000){g.scrollTop+=40;await new Promise(r=>requestAnimationFrame(r));}return g.scrollTop;});
await sleep(1500);
const ids=[]; { const j=await (await fetch(API+"get_cards",{method:"POST",headers:{"content-type":"application/json"},body:JSON.stringify({generation:genBefore,rows:[5,6,7]})})).json(); j.cards.forEach(c=>ids.push(c.id)); }
let cliOut=[]; for(let i=0;i<2;i++){ try{cliOut.push(execFileSync(CLI,["-q","tag",ids[i],"--add",`churn-${i}`],{env,encoding:"utf8"}).trim().slice(0,120));}catch(e){cliOut.push("EXIT "+e.status+" "+String(e.stderr).slice(0,160));} await sleep(1500); }
const endScroll=await scrolling; await sleep(2500);
const genAfter=JSON.parse(await (await fetch(API+"get_app_state",{method:"POST",headers:{"content-type":"application/json"},body:"{}"})).text()).catalog.generation;
const footer=(await p.locator("footer").innerText()).replace(/\n/g," | ");
const shown=await p.locator("[data-ready='1']").count();
const pending=await p.locator("[data-ready='0']").count();
out.churn={genBefore,genAfter,cliOut,scrollEnd:Math.round(endScroll),visibleReady:shown,visiblePlaceholders:pending,footer,anchorBefore,anchorAfter:await p.locator("[data-ready='1']").first().getAttribute("data-asset-id")};
// the UI must still work
await input.fill("crate_0001"); await p.keyboard.press("Enter"); await sleep(1200); out.afterChurnSearchCards=await p.locator("[data-ready='1']").count();
out.errs=[...new Set(errs)].slice(0,8);
console.log(JSON.stringify(out,null,1)); await b.close();
