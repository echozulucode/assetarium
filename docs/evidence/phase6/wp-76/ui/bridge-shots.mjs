// WP-76U screenshots (bridge phase): the same states as shots.mjs, against the real backend through
// the dev bridge. Playwright + system Chrome.
//
//   1. a synthetic pack (generated into /tmp, nothing from any pack): a 150-frame SWF at 30 fps, an
//      OBJ whose MTL names WOODTE~1.PNG beside `wood texture.png`, an FBX-only box with an external
//      texture, a gzip `.blend` (format 1) with a 128x68 TEST thumbnail, isometric and hexagonal
//      TMX with external TSX and PNG, a binary (R2000) DXF and a TXT note. Written by a throwaway
//      example (not committed) over the fixture writers: asset-analyze tests/fixtures/{wp72,
//      wp76a2} (SWF tags, tiles_png, dxf_to_binary) and examples/pathological/wp76_fbx_blend.rs
//      (scene::box_geo with a Video/Texture, blendw::file + gzip);
//   2. `assetarium-cli pack add wp76 --from <it> ...`, `analyze`, `thumbs`;
//   3. `assetarium-bridge --allow-writes` and `vite --mode bridge` on :1420;
//   4. `node docs/evidence/phase6/wp-76/ui/bridge-shots.mjs` (BASE overrides http://localhost:1420).
//
// Checks on the way (each failure is listed and the script exits non-zero):
// - the SWF viewer's timeline equals the get_asset_view DTO, frames are loaded only from
//   `/thumb/{id}/{512|1024}?f=..&v=..`, never `/pack/`, and playback advances;
// - the OBJ's MTL texture is fetched as `wood%20texture.png` (the alias entry), never as `~1`;
// - the FBX card has a rendered thumbnail and the detail panel's 3D viewer shows its texture on
//   the first render;
// - at DPR 2 the scrubber asks for 1024 px frames (512 for the narrow viewer at DPR 1);
// - `.blend` asks for 1024; TMX and DXF raster views load;
// - the hidden-formats note names txt, and the TXT-only note is not in the grid.
// PNGs go next to this script (bridge-*.png).
import { chromium } from "playwright";
import path from "node:path";
import { fileURLToPath } from "node:url";

const OUT = path.dirname(fileURLToPath(import.meta.url));
const BASE = process.env.BASE ?? "http://localhost:1420";
const BRIDGE = process.env.BRIDGE_URL ?? "http://127.0.0.1:1430";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errors = [];
const check = (ok, msg) => {
  if (!ok) errors.push(msg);
};

const browser = await chromium.launch({ executablePath: process.env.CHROME_PATH ?? "/usr/bin/google-chrome", args: ["--no-sandbox", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });

async function bridgeCall(cmd, args) {
  const res = await fetch(`${BRIDGE}/api/${cmd}`, { method: "POST", headers: { "content-type": "application/json", origin: "http://localhost:1420" }, body: JSON.stringify(args) });
  return res.json();
}

const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1 });
const page = await ctx.newPage();
const requests = [];
page.on("request", (r) => requests.push(r.url()));
page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
page.on("console", (m) => {
  if (m.type() === "error") errors.push(`console: ${m.text()}`);
});

const shot = async (name) => {
  await page.screenshot({ path: path.join(OUT, `bridge-${name}.png`) });
  console.log("saved", `bridge-${name}`);
};
const search = async (q) => {
  await page.locator("input[aria-label='Search assets']").fill(q);
  await sleep(800);
};
const showAsset = async (q) => {
  await search(q);
  await page.locator("[data-asset-id]").first().click();
  await page.waitForSelector("[data-detail-id]");
  return page.locator("[data-detail-id]").getAttribute("data-detail-id");
};
const attr = (sel, name) => page.locator(sel).first().getAttribute(name);
const park = () => page.mouse.move(700, 880);

try {
  await page.goto(BASE);
  await page.waitForSelector("[data-asset-id]", { timeout: 20000 });
  await sleep(500);

  // 1. SWF scrubber paused at sample index 10 (frame 13 of 150).
  const swfId = await showAsset("moving_squares");
  const swfView = (await bridgeCall("get_asset_view", { id: swfId })).viewer.view;
  const tl = swfView.timeline;
  console.log(`swf DTO: frames ${tl.frames}, rate ${tl.frameRate}, ${tl.sample.length} samples, sizes ${tl.sizes}, version ${swfView.version}`);
  check(tl.frames === 150 && tl.frameRate === 30 && tl.sample.length === 120 && tl.sample[0] === 1 && tl.sample[119] === 150, `timeline DTO ${JSON.stringify(tl)}`);
  check(JSON.stringify(tl.sizes) === "[512,1024]", `timeline sizes ${tl.sizes}`);
  await page.waitForSelector("[data-testid=swf-scrubber]", { timeout: 20000 });
  await page.waitForSelector("[data-viewer=raster][data-loaded='1']", { timeout: 20000 });
  const ticks = await page.locator("[data-tick]").count();
  check(ticks === tl.sample.length, `scrubber shows ${ticks} ticks, DTO has ${tl.sample.length}`);
  await page.locator("input[type=range][aria-label=Frame]").focus();
  for (let i = 0; i < 10; i++) await page.keyboard.press("ArrowRight");
  await page.waitForSelector(`[data-viewer=raster][data-shown-frame='${tl.sample[10]}']`, { timeout: 20000 });
  await park();
  await sleep(300);
  const label = await page.locator("[data-testid=swf-frame-label]").textContent();
  const fsize = await attr("[data-testid=swf-scrubber]", "data-frame-size");
  console.log("paused:", label, "frame size", fsize);
  // The rule is on the viewer's own width: the detail panel's viewer is narrower than 600 px at DPR 1.
  const vw = await page.locator("[data-viewer=raster]").evaluate((e) => e.clientWidth);
  check(fsize === (vw > 600 ? "1024" : "512"), `frame size ${fsize} for a ${vw} px viewer at DPR 1`);
  check(label === `frame ${tl.sample[10]} / 150`, `label ${label}`);
  await shot("01-swf-scrubber-paused");

  // 2. Mid-play (Space).
  await page.locator("input[type=range][aria-label=Frame]").focus();
  await page.keyboard.press(" ");
  await sleep(1200);
  const playing = await attr("[data-testid=swf-scrubber]", "data-playing");
  const shownA = await attr("[data-viewer=raster]", "data-shown-frame");
  await park();
  await shot("02-swf-scrubber-playing");
  await sleep(500);
  const shownB = await attr("[data-viewer=raster]", "data-shown-frame");
  console.log(`playing=${playing}, shown frame ${shownA} then ${shownB}`);
  check(playing === "1" && shownA !== shownB && shownA !== "12", `playback did not advance (${playing}, ${shownA}, ${shownB})`);
  await page.getByRole("button", { name: "Pause" }).click();
  const swfReqs = requests.filter((u) => u.includes(encodeURIComponent(swfId)) || /moving_squares/.test(u));
  const frameReqs = swfReqs.filter((u) => /[?&]f=\d+/.test(u));
  const badFrames = frameReqs.filter((u) => !new RegExp(`/thumb/${swfId}/(512|1024)\\?f=\\d+&v=${swfView.version}$`).test(u));
  console.log(`swf: ${frameReqs.length} frame requests (${badFrames.length} malformed); e.g. ${frameReqs[0]}`);
  check(frameReqs.length > 0 && badFrames.length === 0, `frame URLs: ${badFrames.slice(0, 3)}`);
  check(!swfReqs.some((u) => u.includes("/pack/")), "SWF bytes were requested from /pack/");

  // 3. OBJ with an 8.3 texture name, through the real loader and the bridge's /pack/.
  const objId = await showAsset("crate");
  const objViewer = (await bridgeCall("get_asset_view", { id: objId })).viewer;
  console.log("obj files:", JSON.stringify(objViewer.files));
  check(objViewer.files.some((f) => f.alias === "obj/woodte~1.png" && f.rel === "obj/wood texture.png"), "no alias entry in the OBJ DTO");
  await page.waitForSelector("[data-viewer=model][data-loading='0'][data-tris]:not([data-tris=''])", { timeout: 30000 });
  await sleep(1200);
  const packReqs = requests.filter((u) => u.includes("/pack/wp76/obj/"));
  console.log("obj pack requests:", packReqs.map((u) => u.slice(u.indexOf("/pack/"))).join(" | "));
  check(packReqs.some((u) => u.endsWith("/pack/wp76/obj/wood%20texture.png")), "the aliased texture was not fetched");
  check(!packReqs.some((u) => /~1/i.test(u)), "the 8.3 short name was requested");
  const objText = await page.locator("[data-viewer=model]").textContent();
  check(!/did not load|Could not load/.test(objText ?? ""), `OBJ viewer problem: ${objText}`);
  await park();
  await shot("03-obj-83-texture");

  // 4. FBX-only: its card thumbnail (a render) in the grid and the detail panel's 3D viewer.
  await showAsset("checker_box");
  const fbxImg = page.locator("[data-asset-id] img").first();
  await fbxImg.waitFor({ timeout: 20000 });
  const fbxNatural = await fbxImg.evaluate(async (im) => {
    if (!im.complete) await new Promise((r) => im.addEventListener("load", r, { once: true }));
    return `${im.naturalWidth}x${im.naturalHeight} ${im.currentSrc}`;
  });
  console.log("fbx card img:", fbxNatural);
  check(!fbxNatural.startsWith("0x"), `FBX card image did not load: ${fbxNatural}`);
  await page.waitForSelector("[data-viewer=model][data-loading='0']", { timeout: 30000 });
  await park();
  await sleep(1200);
  // The texture must show on the first render, with no orbit (it stayed black before the fix).
  // (counted on a screenshot of the viewer: the WebGL canvas does not keep its drawing buffer)
  const vb = await page.locator("[data-viewer=model]").boundingBox();
  const png = await page.screenshot({ clip: { x: vb.x + vb.width / 2 - 30, y: vb.y + vb.height / 2 - 30, width: 60, height: 60 } });
  const box = await page.evaluate(async (b64) => {
    const im = new Image();
    im.src = `data:image/png;base64,${b64}`;
    await im.decode();
    const g = document.createElement("canvas");
    g.width = im.width;
    g.height = im.height;
    const x = g.getContext("2d");
    x.drawImage(im, 0, 0);
    const d = x.getImageData(0, 0, im.width, im.height).data;
    let yellow = 0;
    for (let i = 0; i < d.length; i += 4) if (d[i] > 150 && d[i + 1] > 120 && d[i + 2] < 90) yellow++;
    return yellow;
  }, png.toString("base64"));
  console.log("fbx viewer yellow checker pixels at the centre:", box);
  check(box > 50, `FBX viewer shows no texture on its first render (${box} yellow pixels)`);
  await shot("04-fbx-only-card-and-detail");

  // 5. .blend: the embedded thumbnail as a raster view, one size (1024).
  await showAsset("meadow_scene");
  await page.waitForSelector("[data-viewer=raster][data-loaded='1']", { timeout: 20000 });
  const blendSize = await attr("[data-viewer=raster]", "data-view-size");
  console.log("blend view size:", blendSize);
  check(blendSize === "1024", `blend view size ${blendSize}`);
  await park();
  await sleep(300);
  await shot("05-blend-raster");

  // 6-8. TMX isometric, TMX hexagonal, binary DXF.
  for (const [q, name] of [["iso_map", "06-tmx-isometric"], ["hex_map", "07-tmx-hexagonal"], ["plan_binary", "08-dxf-binary"]]) {
    await showAsset(q);
    await page.waitForSelector("[data-viewer=raster][data-loaded='1']", { timeout: 20000 });
    const nat = await page.locator("[data-testid=raster-image]").evaluate((im) => `${im.naturalWidth}x${im.naturalHeight}`);
    console.log(name, "render", nat);
    await park();
    await sleep(300);
    await shot(name);
  }

  // 9. Hidden formats: the status-bar note names txt; the TXT-only asset is not in the grid.
  await search("");
  await sleep(600);
  const filters = page.locator("aside[aria-label='Filters']");
  for (const t of ["Folders", "Pack", "Kind", "Category", "Tags"]) {
    const b = filters.getByRole("button", { name: new RegExp(`^${t}`) }).first();
    if ((await b.count()) && (await b.getAttribute("aria-expanded")) === "true") await b.click();
  }
  const formatSection = filters.locator("section", { has: page.getByRole("button", { name: /^Format/ }) });
  const more = formatSection.getByRole("button", { name: /^Show \d+ more/ });
  if (await more.count()) await more.click();
  await page.waitForSelector("[data-testid=hidden-note]");
  const note = await page.getByTestId("hidden-note").textContent();
  const cards = await page.locator("[data-asset-id]").count();
  const gridNames = await page.locator("[data-asset-id]").allTextContents();
  console.log("hidden note:", note, "| cards", cards);
  check(/txt/.test(note ?? "") && /1 asset hidden/.test(note ?? ""), `hidden note: ${note}`);
  check(!gridNames.some((t) => /build_notes/.test(t)), "the TXT-only asset is in the grid");
  await park();
  await sleep(300);
  await shot("09-hidden-formats-note");

  // 10. The dialog from the note: the default list checked and the reset label.
  await page.getByTestId("hidden-note").getByRole("button", { name: "change" }).click();
  await page.waitForSelector("[data-testid=hidden-formats-dialog] [data-format=txt]");
  const checked = await page.locator("[data-testid=hidden-formats-dialog] [data-format] input:checked").evaluateAll((els) => els.map((e) => e.closest("[data-format]").dataset.format));
  const reset = await page.locator("[data-testid=hidden-formats-dialog] button", { hasText: "Reset to" }).textContent();
  console.log("dialog checked:", checked.join(","), "|", reset);
  check(checked.join(",") === "meta,txt,url,xml", `dialog checked ${checked}`);
  await page.locator("[data-testid=hidden-formats-dialog] [data-format=txt]").scrollIntoViewIfNeeded();
  await page.mouse.move(10, 10);
  await sleep(300);
  await shot("10-hidden-formats-dialog");

  // 11. DPR 2: the same viewer asks for 1024 px frames.
  const hi = await (await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 })).newPage();
  await hi.goto(BASE);
  await hi.waitForSelector("[data-asset-id]", { timeout: 20000 });
  await hi.locator("input[aria-label='Search assets']").fill("moving_squares");
  await sleep(800);
  await hi.locator("[data-asset-id]").first().click();
  await hi.waitForSelector("[data-viewer=raster][data-loaded='1']", { timeout: 20000 });
  const hiSize = await hi.locator("[data-testid=swf-scrubber]").getAttribute("data-frame-size");
  const hiSrc = await hi.locator("[data-testid=raster-image]").evaluate((im) => `${im.naturalWidth}x${im.naturalHeight} ${im.currentSrc}`);
  console.log(`DPR 2: frame size ${hiSize}, ${hiSrc}`);
  check(hiSize === "1024" && hiSrc.startsWith("1024x1024") && hiSrc.includes("/1024?f=1&v="), `DPR 2 frames: ${hiSize} ${hiSrc}`);
  await hi.context().close();
} catch (e) {
  errors.push(`script: ${e.stack ?? e}`);
} finally {
  await browser.close();
}

if (errors.length) {
  console.log("\nErrors:\n" + [...new Set(errors)].join("\n"));
  process.exitCode = 1;
}
