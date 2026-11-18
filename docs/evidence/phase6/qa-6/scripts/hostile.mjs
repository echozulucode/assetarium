import { chromium } from "/work/wt/qa-6/node_modules/playwright/index.mjs";
import { execSync } from "node:child_process";
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const MODE=process.argv[2]; // "html" | "huge"
const HTML=[`<img src=x onerror="window.__pwned=1">`,`"><svg onload="window.__pwned=2">`,`<script>window.__pwned=3</script>`,`javascript:window.__pwned=4`,`</title><b id=injected>x</b>`];
const SZ=Number(process.env.HUGE||10*1024*1024); const huge="A".repeat(SZ);
const b = await chromium.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox","--enable-precise-memory-info"] });
const ctx=await b.newContext({ viewport: { width: 1440, height: 900 } }); const p = await ctx.newPage();
const errs=[], reqs=[]; p.on("pageerror",e=>errs.push(e.message.slice(0,200))); p.on("console",m=>m.type()==="error"&&errs.push(m.text().slice(0,200)));
p.on("request",r=>{ if(!/localhost:1420|127\.0\.0\.1:1430\/api|data:/.test(r.url())) reqs.push(r.url().slice(0,150)); });
p.on("dialog",d=>{errs.push("DIALOG "+d.message()); d.dismiss();});
await p.route("**/api/get_cards", async route=>{
  const resp=await route.fetch(); const j=await resp.json();
  j.cards.forEach((c,i)=>{
    if(MODE==="huge"){ if(i===0){c.name=huge;}  }
    else { const h=HTML[i%HTML.length]; c.name=h; c.handle=HTML[(i+1)%HTML.length]; c.tags=[HTML[(i+2)%HTML.length]]; c.category=HTML[(i+3)%HTML.length]; c.pack=HTML[(i+4)%HTML.length]; c.formats=[HTML[i%HTML.length]]; c.thumbVersion=`1&x=../../api/get_app_state#`; }
  });
  await route.fulfill({ response: resp, json: j });
});
await p.route("**/api/get_asset_view", async route=>{
  const resp=await route.fetch(); const j=await resp.json();
  if(MODE==="huge"){ if(!process.env.NODETAIL) if(!process.env.NODETAIL) j.detail.name=huge; } else { j.detail.name=HTML[0]; j.detail.handle=HTML[1]; j.detail.tags=HTML.map(h=>({tag:h,source:"rules",provisional:false})); }
  await route.fulfill({ response: resp, json: j });
});
await p.route("**/api/facet_counts", async route=>{
  const resp=await route.fetch(); const j=await resp.json();
  if(MODE==="html"){ for(const g of j.groups??[]){ for(const v of g.values??[]) v.value=HTML[0]; } }
  await route.fulfill({ response: resp, json: j });
});
const t0=Date.now();
await p.goto("http://localhost:1420/"); await p.waitForSelector("[data-ready='1']",{timeout:30000}).catch(()=>errs.push("gallery never painted"));
const tPaint=Date.now()-t0; await sleep(1500);
const first=p.locator("[data-asset-id]").first();
const tc=Date.now(); await first.click(); await p.waitForSelector("[data-detail-id]",{timeout:30000}).catch(()=>errs.push("detail never opened")); const tDetail=Date.now()-tc; await sleep(1500);
// is the main thread responsive?
const lag=await p.evaluate(()=>new Promise(r=>{const t=performance.now();setTimeout(()=>r(performance.now()-t),0)}));
const t1=Date.now(); await p.locator("input[aria-label='Search assets']").fill("crate"); await p.keyboard.press("Enter"); await p.waitForFunction(()=>document.querySelectorAll("[data-ready='1']").length>0&&true,null,{timeout:30000}).catch(()=>errs.push("search never painted")); const tSearch=Date.now()-t1;
const pwned=await p.evaluate(()=>({pwned:window.__pwned??null, injected:!!document.getElementById("injected"), scripts:document.querySelectorAll("script").length, imgsWithOnerror:document.querySelectorAll("img[onerror]").length, svgOnload:document.querySelectorAll("svg[onload]").length, titleText:document.title.slice(0,60)}));
await p.screenshot({path:`/work/qa6-shots/hostile-${MODE}-${SZ}.png`,timeout:20000}).catch(()=>errs.push("screenshot timeout"));
let rss=null; try{rss=Math.round(Math.max(...execSync("ps -eo rss,args").toString().split("\n").filter(l=>l.includes("--type=renderer")).map(l=>Number(l.trim().split(/\s+/)[0])))/1024)}catch{}
console.log(JSON.stringify({MODE,tPaint,tDetail,mainThreadLagMs:Math.round(lag),tSearchMs:tSearch,pwned,rendererRssMB:rss,foreignRequests:[...new Set(reqs)].slice(0,8),errs:[...new Set(errs)].slice(0,8)},null,1));
await b.close();
