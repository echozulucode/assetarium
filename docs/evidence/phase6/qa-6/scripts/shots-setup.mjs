import { chromium } from "/work/wt/qa-6/node_modules/playwright/index.mjs";
const OUT="/work/wt/qa-6/docs/evidence/phase6/qa-6";
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const b = await chromium.launch({ executablePath: "/usr/bin/google-chrome", args: ["--no-sandbox"] });
const p = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
const errs=[]; p.on("console", m => m.type()==="error" && errs.push(m.text())); p.on("pageerror", e => errs.push("pageerror "+e.message));
await p.goto("http://localhost:1421/");
await p.waitForSelector("text=Open your asset catalog");
await sleep(400);
await p.screenshot({ path: `${OUT}/01-setup.png` });
const res={};
for (const [name,dir] of [["02-setup-error-missing","/tmp/does-not-exist-qa6"],["02b-setup-error-inside-pack-root","/mnt/user-data/uploads/game-assets/The Complete KayKit Collection v6.1"],["02c-setup-error-relative","..\\..\\x"]]) {
  await p.getByLabel("Catalog folder").fill(dir);
  await p.getByRole("button", { name: "Open", exact: true }).click();
  await p.waitForSelector("[role=alert]"); await sleep(300);
  res[name]=await p.locator("[role=alert]").first().innerText();
  await p.screenshot({ path: `${OUT}/${name}.png` });
}
console.log(JSON.stringify({res,errs},null,1));
await b.close();
