// QA-6 bridge run: every §19.5.6 state through the release bridge. Synthetic/chrome shots -> PUB, commercial -> PRIV.
import { chromium } from "/work/wt/qa-6/node_modules/playwright/index.mjs";
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
const PUB="/work/wt/qa-6/docs/evidence/phase6/qa-6", PRIV="/work/qa6-shots";
const BASE="http://localhost:1420/";
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const b = await chromium.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox","--use-angle=swiftshader","--use-gl=angle","--enable-unsafe-swiftshader","--ignore-gpu-blocklist","--autoplay-policy=no-user-gesture-required","--enable-precise-memory-info"] });
const p = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
const errors=[], report={}, notes=[];
p.on("pageerror", e => errors.push("pageerror: "+e.message));
p.on("console", m => m.type()==="error" && errors.push("console: "+m.text()));
const pub=(n,t=p,o={})=>t.screenshot({path:`${PUB}/${n}.png`,...o});
const priv=(n,t=p,o={})=>t.screenshot({path:`${PRIV}/${n}.png`,...o});
const input=()=>p.locator("input[aria-label='Search assets']");
const search=async q=>{await input().fill(q);await p.keyboard.press("Enter");await sleep(700);};
const open=async(q,name)=>{await search(q);const c=name?p.locator("[data-asset-id]",{hasText:name}).first():p.locator("[data-asset-id]").first();await c.click();await p.waitForSelector("[data-detail-id]");await sleep(900);};
const detail=p.locator("aside[aria-label='Details']");
const step=async(name,fn)=>{try{await fn();}catch(e){notes.push(`${name}: FAILED ${String(e.message).split("\n")[0]}`);await p.screenshot({path:`${PRIV}/zz-fail-${name}.png`}).catch(()=>{});}};
const modelLoaded=()=>p.waitForFunction(()=>document.querySelector("[data-viewer='model']")?.getAttribute("data-loading")==="0",null,{timeout:60000});

let t0=Date.now();
await p.goto(BASE); await p.waitForSelector("[data-ready='1'] img",{timeout:30000});
await p.waitForFunction(()=>[...document.querySelectorAll("[data-ready='1'] img")].some(i=>i.complete&&i.naturalWidth>0));
report.firstPaintMs=Date.now()-t0; await sleep(1500);
await step("gallery",async()=>{await priv("03-gallery"); await pub("03a-statusbar",p.locator("footer")); await pub("03b-topbar",p.locator("header").first()).catch(()=>{});});

await step("search",async()=>{
  await search("door -broken wall*"); await priv("04-search-words");
  await input().fill("re:door_(wood"); await p.keyboard.press("Enter"); await sleep(500);
  report.badRegex=await p.locator("[role=alert]").allInnerTexts().catch(()=>[]);
  await priv("05-search-bad-regex"); await pub("05a-search-bad-regex-chrome",p,{clip:{x:0,y:0,width:1440,height:120}});
  await search("flux capacitor"); await priv("06-no-results"); await pub("06a-no-results-chrome",p,{clip:{x:264,y:52,width:836,height:400}});
  await input().fill(""); await p.keyboard.press("Enter"); await sleep(400);
  await p.getByRole("button",{name:"Search syntax"}).click(); await sleep(300);
  await priv("07-syntax-help"); await p.keyboard.press("Escape");
});

await step("facets",async()=>{
  await p.getByRole("checkbox",{name:/^KayKit/}).first().click();
  await sleep(500);
  await p.getByRole("checkbox",{name:/^character/}).first().click(); await sleep(500);
  await p.getByRole("checkbox",{name:/^gltf/}).first().click(); await sleep(700);
  await priv("08-facets-applied");
  report.chips=await p.locator("[aria-label='Active filters']").innerText().catch(()=>null);
  await p.getByRole("button",{name:"Clear all"}).first().click().catch(()=>{}); await sleep(600);
  report.chipsAfterClear=await p.locator("[aria-label='Active filters']").count();
  // expand collapsed groups: tile size, licence, status
  for (const g of ["Tile size","License","Status","Colour"]) await p.locator("aside[aria-label='Filters'] button",{hasText:g}).first().click().catch(()=>{});
  await sleep(300);
  await p.locator("aside[aria-label='Filters'] > div, aside[aria-label='Filters']").first().evaluate(e=>{const s=[...e.querySelectorAll("*")].find(x=>x.scrollHeight>x.clientHeight+50&&getComputedStyle(x).overflowY!=="visible");s&&(s.scrollTop=9999)});
  await sleep(300); await pub("08b-facets-panel-lower",p.locator("aside[aria-label='Filters']"));
  report.facetsPanelText=await p.locator("aside[aria-label='Filters']").innerText();
});
await p.getByRole("button",{name:"Clear all"}).first().click().catch(()=>{}); await sleep(500);
await step("tree",async()=>{
  await p.locator("aside[aria-label='Filters'] [role=treeitem], aside[aria-label='Filters'] button[aria-label='Expand']").first().click().catch(()=>{});
  await p.getByRole("button",{name:"Expand"}).first().click(); await sleep(500);
  await p.getByRole("button",{name:"Expand"}).first().click().catch(()=>{}); await sleep(400);
  await priv("13-folder-tree"); await pub("13a-folder-tree-chrome",p.locator("aside[aria-label='Filters']"),{clip:{x:0,y:90,width:264,height:300}});
});

await p.getByRole("button",{name:"Clear all"}).first().click().catch(()=>{}); await sleep(500);
await step("multiselect",async()=>{
  await search("crate"); const c=p.locator("[data-asset-id]");
  await c.nth(0).click(); await c.nth(2).click({modifiers:["Shift"]}); await sleep(500);
  await priv("09-multi-select");
  report.selectionBar=await p.locator("[role=toolbar][aria-label='Selection actions']").innerText().catch(()=>null);
  await pub("09a-selection-toolbar",p.locator("[role=toolbar][aria-label='Selection actions']")).catch(()=>{});
  // keyboard
  await p.locator("[role=grid]").focus(); await p.keyboard.press("ArrowRight"); await p.keyboard.press("ArrowDown"); await sleep(300);
  report.keyboardDetail=await p.locator("[data-detail-id]").count();
  await priv("09b-keyboard-nav");
});

await step("detail-model",async()=>{
  await open("knight","Knight"); await modelLoaded(); await sleep(500);
  await priv("10-detail-model");
  const az0=Number(await p.locator("[data-viewer='model']").getAttribute("data-azimuth"));
  const box=await p.locator("[data-viewer='model'] canvas").boundingBox();
  await p.mouse.move(box.x+box.width/2-100,box.y+box.height/2); await p.mouse.down(); await p.mouse.move(box.x+box.width/2+100,box.y+box.height/2,{steps:10}); await p.mouse.up(); await sleep(400);
  const az1=Number(await p.locator("[data-viewer='model']").getAttribute("data-azimuth"));
  report.knightDrag={az0,az1,tris:await p.locator("[data-viewer='model']").getAttribute("data-tris")};
  await priv("10a-model-rotated",p.locator("[data-viewer-kind]").first());
  for (const n of [/wireframe/i,/grid/i]) await p.getByRole("button",{name:n}).first().click().catch(e=>notes.push("toggle "+n+" missing")); await sleep(500);
  await priv("10b-model-wireframe-grid-toggled",p.locator("[data-viewer-kind]").first());
  report.bounds=await p.getByTestId("bounds").innerText().catch(()=>null);
  const sel=p.getByLabel("Animation clip"); const opts=await sel.locator("option").evaluateAll(os=>os.map(o=>[o.value,o.textContent]));
  report.clipOptions=opts.length; const shared=opts.find(([v])=>v.startsWith("src:"));
  if(shared){await sel.selectOption(shared[0]);await sleep(900);const a=Number(await p.locator("[data-viewer='model']").getAttribute("data-clip-time"));await sleep(500);const c=Number(await p.locator("[data-viewer='model']").getAttribute("data-clip-time"));report.sharedClip={label:shared[1],t:[a,c]};await priv("10c-model-shared-clip",p.locator("[data-viewer-kind]").first());}
  await priv("10d-detail-full-tags-kits-actions");
});
await step("related",async()=>{
  await p.locator("[role=radio]",{hasText:"Rig"}).click();
  await p.waitForFunction(()=>Number(document.querySelector("[data-related-mode='rig']")?.getAttribute("data-related-count"))>0,null,{timeout:15000}).catch(()=>{});
  report.relatedRig=(await p.locator("[data-related-mode='rig'] li").allInnerTexts()).length;
  await priv("11-related-rig",p.locator("[data-related-mode]"));
  for(const m of ["Kit","Family"]){await p.locator("[role=radio]",{hasText:m}).click().catch(()=>{});await sleep(500);report["related"+m]=(await p.locator("[data-related-mode] li").allInnerTexts()).length;}
});
await step("image",async()=>{
  await open("synth_gem","synth_gem"); await p.waitForSelector("[data-viewer='image']",{timeout:15000});
  for(let i=0;i<2;i++) await p.getByLabel("Zoom in").click().catch(()=>{}); await sleep(400);
  await pub("12-image-viewer-synthetic",detail);
  report.pixelReadout=await p.getByTestId("pixel-readout").innerText().catch(()=>null);
});
await step("sheet",async()=>{
  await open("synth_tiles","synth_tiles"); await p.waitForSelector("[data-viewer='sheet'],[data-viewer='image']",{timeout:15000}); await sleep(600);
  report.gridSummary=await p.getByTestId("grid-summary").innerText().catch(()=>null);
  await pub("12b-sheet-slicer-grid-synthetic",detail);
  const sheet=p.locator("[data-viewer='sheet'] canvas, [data-viewer='sheet'] img, [data-viewer='sheet']").first(); const bx=await sheet.boundingBox();
  await p.mouse.move(bx.x+bx.width*0.3,bx.y+bx.height*0.3); await sleep(300);
  report.hover=await p.getByTestId("selected-cell").innerText().catch(()=>null);
  await pub("12c-sheet-slicer-hover-synthetic",detail);
  await p.getByLabel("Selected row animation").click().catch(()=>{}); await sleep(600);
  await pub("12d-sheet-anim-synthetic",detail);
});
await step("audio",async()=>{
  await open("synth_chime","synth_chime"); await p.waitForSelector("[data-viewer='audio']",{timeout:15000}); await sleep(800);
  await p.getByLabel("Play",{exact:true}).click(); await sleep(700);
  report.audio={time:await p.locator("[data-viewer='audio']").getAttribute("data-time"),meta:await p.getByTestId("audio-meta").innerText().catch(()=>null),timeLbl:await p.getByTestId("audio-time").innerText().catch(()=>null)};
  await pub("13-audio-player-synthetic",detail);
  const wf=p.getByLabel("Waveform. Click or drag to seek."); const wb=await wf.boundingBox(); await p.mouse.click(wb.x+wb.width*0.8,wb.y+wb.height/2); await sleep(400);
  report.audioAfterSeek=await p.locator("[data-viewer='audio']").getAttribute("data-time");
});
await step("font",async()=>{
  await open("synth_font","synth_font"); await sleep(1000);
  await p.getByLabel("Sample text").fill("Assetarium 0123 QA-6 gjpqy").catch(()=>{}); await sleep(500);
  await pub("14-font-viewer-synthetic",detail);
});
await step("tags",async()=>{
  await open("ammo_crate","ammo_crate"); await p.waitForSelector("[data-tag-editor]");
  await priv("15-tag-editor-view"); await pub("15a-tag-editor-chrome",p.locator("[data-tag-editor]"));
  await p.locator("[data-tag-editor] button",{hasText:"Edit"}).click(); await p.getByLabel("Add tag").fill("qa6 marker"); await p.keyboard.press("Enter");
  await p.getByLabel("Category").selectOption({index:2}).catch(()=>{}); await sleep(200); await pub("15b-tag-editor-editing",p.locator("[data-tag-editor]"));
  await p.locator("[data-tag-editor] button",{hasText:"Save"}).click();
  await p.waitForFunction(()=>document.querySelector("[data-tag-editor] [data-tag='qa6-marker']"),null,{timeout:15000}); await sleep(400);
  report.tagSaved=true; await pub("15c-tag-editor-saved",p.locator("[data-tag-editor]"));
});
await step("import",async()=>{
  await search("crate"); const cards=p.locator("[data-ready='1']");
  await cards.nth(0).click(); await cards.nth(1).click({modifiers:["Control"]}); await sleep(400);
  await p.locator("[role=toolbar][aria-label='Selection actions'] button",{hasText:"Import"}).click();
  await p.waitForSelector("[data-import-dialog='open'] input[type=radio]:checked",{timeout:15000}); await sleep(300);
  await pub("16-import-dialog",p.locator("[role=dialog]"));
  await p.getByRole("dialog").getByRole("button",{name:"Import",exact:true}).click();
  await p.waitForSelector("[data-import-dialog='done']",{timeout:30000}); await sleep(300);
  report.importResult=await p.getByTestId("import-result").innerText(); await pub("16b-import-result",p.locator("[role=dialog]"));
  await p.getByRole("dialog").getByRole("button",{name:"Close",exact:true}).last().click();
  try{report.syncCheck={exit:0,out:execFileSync("/work/target-qa6/release/assetarium-cli",["sync","--check"],{cwd:"/tmp/qa6/godot-demo",encoding:"utf8",env:process.env})};}catch(e){report.syncCheck={exit:e.status,out:String(e.stdout)+String(e.stderr)};}
});
await step("jobs",async()=>{
  await p.keyboard.press("Escape"); await p.locator("button[aria-label='Jobs']").click(); await sleep(300);
  await pub("17a-jobs-menu",p,{clip:{x:1020,y:640,width:420,height:260}});
  await p.getByRole("menuitem",{name:/Render thumbnails/}).click();
  await p.waitForSelector("footer [data-job]",{timeout:15000}).catch(()=>notes.push("jobs: progress strip never appeared (fast job?)"));
  await pub("17-jobs-progress-statusbar",p.locator("footer"));
  await p.waitForFunction(()=>!document.querySelector("footer [data-job]"),null,{timeout:120000}).catch(()=>{});
  await pub("17b-jobs-done-statusbar",p.locator("footer"));
  await p.locator("button[aria-label='Settings']").click().catch(()=>{}); await sleep(300); await pub("17c-settings-menu",p,{clip:{x:1040,y:50,width:400,height:300}}); await p.keyboard.press("Escape");
});
report.jsHeapMB=Math.round((await p.evaluate(()=>performance.memory?.usedJSHeapSize??0))/1048576);
try{report.rendererRssMB=Math.round(Math.max(...execFileSync("ps",["-eo","rss,args"],{encoding:"utf8"}).split("\n").filter(l=>l.includes("--type=renderer")).map(l=>Number(l.trim().split(/\s+/)[0])))/1024);}catch{}
writeFileSync(`${PUB}/shots-main-run.json`,JSON.stringify({...report,notes,errors},null,2));
console.log(JSON.stringify({...report,notes,errors},null,1)); await b.close();
