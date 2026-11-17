// WP-S3 driver (container emulation, SwiftShader).
//   node run.mjs --assets <ASSET_ROOT> --emu <path to emu-server binary> [--port 8123] [--csp "..."] [--out out] [--shots shots]
// Starts emu-server (tauri.localhost + pack.localhost), drives headless Chrome through the acceptance rows,
// writes out/results.json, out/requests.ndjson, shots/*.png.
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import { createRequire } from 'node:module';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(path.join(here, 'viewer', 'package.json'));
const { chromium } = require('playwright-core');
const argv = Object.fromEntries(process.argv.slice(2).reduce((a, x, i, r) => (x.startsWith('--') ? [...a, [x.slice(2), r[i + 1] && !r[i + 1].startsWith('--') ? r[i + 1] : '1']] : a), []));
const assets = argv.assets ?? process.env.ASSETS;
if (!assets) throw new Error('pass --assets <dir containing the pack folders> (or set ASSETS)');
const emuBin = argv.emu ?? process.env.EMU_SERVER ?? path.join(here, 'emu-server', 'target', 'release', 'emu-server');
const port = +(argv.port ?? 8123);
const outDir = path.resolve(argv.out ?? path.join(here, 'out'));
const shotDir = path.resolve(argv.shots ?? path.join(here, 'shots'));
const viewerDir = path.join(here, 'viewer');
const cases = JSON.parse(fs.readFileSync(path.join(viewerDir, 'cases.json'), 'utf8'));
fs.mkdirSync(outDir, { recursive: true }); fs.mkdirSync(shotDir, { recursive: true });
const logPath = path.join(outDir, 'requests.ndjson');
const TAURI = 'http://tauri.localhost', PACK = 'http://pack.localhost';
const median = (v) => { const s = [...v].sort((a, b) => a - b); return s[Math.floor(s.length / 2)]; };
const stats = (v) => ({ median: +median(v).toFixed(1), max: +Math.max(...v).toFixed(1), n: v.length });

// ---- security fixture: a temp pack with a symlink pointing outside (must live under /tmp) ----
const secRoot = path.join(os.tmpdir(), 's3-secpack'), secOutside = path.join(os.tmpdir(), 's3-secoutside');
fs.rmSync(secRoot, { recursive: true, force: true }); fs.rmSync(secOutside, { recursive: true, force: true });
fs.mkdirSync(path.join(secRoot, 'Sub Dir 2.0'), { recursive: true }); fs.mkdirSync(secOutside, { recursive: true });
fs.writeFileSync(path.join(secOutside, 'secret.png'), 'SECRET'); fs.writeFileSync(path.join(secRoot, 'ok.png'), 'OK');
fs.writeFileSync(path.join(secRoot, 'Sub Dir 2.0', 'a b.c.png'), 'DOTS');
fs.symlinkSync(path.join(secOutside, 'secret.png'), path.join(secRoot, 'link.png'));
fs.symlinkSync(secOutside, path.join(secRoot, 'linkdir'));

// ---- emu-server ----
const packArgs = Object.entries(cases.packs).flatMap(([id, dir]) => ['--pack', `${id}=${path.join(assets, dir)}`]).concat(['--pack', `sec=${secRoot}`]);
const emuArgs = ['--port', String(port), '--viewer', viewerDir, '--origin', TAURI, '--log', logPath, ...packArgs, ...(argv.csp ? ['--csp', argv.csp] : [])];
const emu = spawn(emuBin, emuArgs, { stdio: ['ignore', 'inherit', 'inherit'] });
process.on('exit', () => emu.kill());
await new Promise((r) => setTimeout(r, 600));
const mark = (label) => new Promise((res, rej) => http.get({ host: '127.0.0.1', port, path: `/__mark/${encodeURIComponent(label)}`, headers: { Host: 'tauri.localhost' } }, (r) => { r.resume(); r.on('end', res); }).on('error', rej));

const chromeArgs = ['--no-sandbox', '--headless=new', '--use-angle=swiftshader', '--use-gl=angle', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist',
  '--renderer-process-limit=1', '--disable-background-timer-throttling', '--disable-renderer-backgrounding', '--disable-dev-shm-usage',
  `--host-resolver-rules=MAP tauri.localhost 127.0.0.1:${port}, MAP pack.localhost 127.0.0.1:${port}`];
const consoleLog = [];
async function launch(url = `${TAURI}/`) {
  const browser = await chromium.launch({ executablePath: process.env.CHROME ?? '/usr/bin/google-chrome', headless: true, args: chromeArgs });
  const ctx = await browser.newContext({ viewport: { width: 640, height: 640 } });
  const page = await ctx.newPage();
  page.on('console', (m) => consoleLog.push({ type: m.type(), text: m.text() }));
  page.on('pageerror', (e) => consoleLog.push({ type: 'pageerror', text: e.message }));
  page.on('requestfailed', (r) => consoleLog.push({ type: 'requestfailed', text: `${r.url()} ${r.failure()?.errorText}` }));
  await page.goto(url);
  await page.waitForFunction(() => window.__ready === true, null, { timeout: 60000 });
  await page.evaluate(() => window.__s3.ready);
  return { browser, page };
}
const ev = (page, fn, arg) => page.evaluate(fn, arg);
const shot = async (page, name) => { const p = path.join(shotDir, name); await page.screenshot({ path: p, clip: { x: 0, y: 0, width: 640, height: 640 } }); return p; };
let diffPage; const diffBrowser = await chromium.launch({ executablePath: process.env.CHROME ?? '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox'] }); diffPage = await diffBrowser.newPage();
async function meanAbsDiff(a, b) {
  const A = fs.readFileSync(a).toString('base64'), B = fs.readFileSync(b).toString('base64');
  return diffPage.evaluate(async ([a64, b64]) => {
    const dec = async (s) => { const bin = atob(s); const u = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) u[i] = bin.charCodeAt(i); const bm = await createImageBitmap(new Blob([u], { type: 'image/png' })); const c = new OffscreenCanvas(bm.width, bm.height); const x = c.getContext('2d'); x.drawImage(bm, 0, 0); return x.getImageData(0, 0, bm.width, bm.height).data; };
    const [da, db] = [await dec(a64), await dec(b64)]; let s = 0, n = 0;
    for (let i = 0; i < da.length; i += 4) for (let k = 0; k < 3; k++) { s += Math.abs(da[i + k] - db[i + k]); n++; }
    return s / n;
  }, [A, B]);
}
const maxDelta = (x, y) => Math.max(...x.map((v, i) => Math.abs(v - y[i])));

const results = { env: {}, loads: {}, clips: {}, orbit: {}, dispose: null, security: {}, encoding: {}, selftest: null, console: {}, companions: {}, rows: {} };
const t0 = Date.now();

// ================= per-case flow =================
let chromeVersion = '';
for (const c of cases.models) {
  await mark(`begin:${c.id}`);
  const { browser, page } = await launch();
  chromeVersion = browser.version();
  const L = { cold: null, warm: [] };
  const clipL = { cold: null, warm: [] };
  for (let i = 0; i < 6; i++) {
    const r = await ev(page, (id) => window.__s3.load(id), c.id);
    if (r.status !== 'ok') { L.error = r; console.error('LOAD ERROR', JSON.stringify(r)); break; }
    (i === 0 ? (L.cold = r) : L.warm.push(r));
    if (c.clipFile) {
      const cr = await ev(page, (id) => window.__s3.loadClips(id), c.id);
      (i === 0 ? (clipL.cold = cr) : clipL.warm.push(cr));
    }
  }
  const last = L.warm.at(-1) ?? L.cold;
  results.loads[c.id] = L.error ? { status: 'fail', error: L.error } : {
    status: 'ok', format: c.format, tris: L.cold.tris, joints: L.cold.joints, ownClips: L.cold.ownClips.length, glRenderer: L.cold.glRenderer,
    cold: { loadMs: +L.cold.loadMs.toFixed(1), firstFrameMs: +L.cold.firstFrameMs.toFixed(1) },
    warm: { loadMs: stats(L.warm.map((x) => x.loadMs)), firstFrameMs: stats(L.warm.map((x) => x.firstFrameMs)) },
    loaderRequested: L.cold.requestedByLoader, failedByLoader: L.cold.failed, warnings: [...new Set(L.cold.warnings)],
  };
  if (c.clipFile && !L.error) {
    results.loads[c.id + ':clips'] = { status: 'ok', format: c.clipFile.format, tris: clipL.cold.tris, clipCount: clipL.cold.clipNames.length,
      cold: { loadMs: +clipL.cold.loadMs.toFixed(1) }, warm: { loadMs: stats(clipL.warm.map((x) => x.loadMs)) }, loaderRequested: clipL.cold.requestedByLoader };
  }
  // ---- clip binding + playing ----
  let bind = null;
  const picked = c.joints ?? [];
  if (!L.error) {
    if (c.clipFile) {
      const cl = clipL.warm.at(-1);
      bind = await ev(page, (n) => window.__s3.bindClip(n), c.clip);
      results.clips[c.id] = { clipFile: c.clipFile.file.path, clipNames: cl.clipNames, rigJoints: cl.rigJoints, clipFileJoints: cl.clipFileJoints, jointSetsEqual: cl.jointSetsEqual,
        rigMinusClipFile: cl.rigMinusClipFile, clipFileMinusRig: cl.clipFileMinusRig, trackNodesNotInRig: cl.trackNodesNotInRig, sampleBoneNames: cl.sampleBoneNames, bind };
    } else if (c.ownClip) {
      bind = await ev(page, (n) => window.__s3.bindClip(n, true), c.ownClip);
      results.clips[c.id] = { own: true, clipNames: last.ownClips, bind };
    }
  }
  const shots = {};
  if (!L.error) {
    if (bind?.status === 'ok') {
      await ev(page, () => window.__s3.setTime(0));
      shots.t0 = await shot(page, `${c.id}-t0.png`);
      const A = await ev(page, (j) => window.__s3.jointMatrices(j), picked);
      await ev(page, () => window.__s3.setTime(0.5));
      shots.t05 = await shot(page, `${c.id}-t0.5.png`);
      const B = await ev(page, (j) => window.__s3.jointMatrices(j), picked);
      results.clips[c.id].delta = { allMax: +Math.max(...Object.keys(A.all).map((k) => maxDelta(A.all[k], B.all[k]))).toExponential(3),
        picked: Object.fromEntries(picked.map((k) => [k, A.pick[k] && B.pick[k] ? { found: A.pick[k].found, maxAbsDelta: +maxDelta(A.pick[k].m, B.pick[k].m).toExponential(3) } : null])) };
      results.clips[c.id].play = await ev(page, () => window.__s3.play(2000));
      await ev(page, () => window.__s3.setTime(0.5)); // pause at 0.5 for orbit
    } else {
      await ev(page, () => window.__s3.render());
      shots.t0 = await shot(page, `${c.id}-t0.png`);
      shots.t05 = await shot(page, `${c.id}-t0.5.png`); // static asset: identical by construction
    }
    // ---- orbit: real mouse drag then wheel ----
    const v0 = await ev(page, () => window.__s3.view());
    const base = await shot(page, `${c.id}-pre-orbit.png`);
    await page.mouse.move(220, 320); await page.mouse.down();
    for (let k = 1; k <= 10; k++) await page.mouse.move(220 + k * 20, 320);
    await page.mouse.up();
    await page.waitForTimeout(150);
    const v1 = await ev(page, () => window.__s3.view());
    const afterDrag = await shot(page, `${c.id}-orbit.png`);
    await page.mouse.move(320, 320); await page.mouse.wheel(0, -400); await page.waitForTimeout(150);
    const v2 = await ev(page, () => window.__s3.view());
    const afterWheel = await shot(page, `${c.id}-wheel.png`);
    results.orbit[c.id] = {
      azimuthBefore: v0.azimuth, azimuthAfter: v1.azimuth, azimuthDelta: Math.abs(v1.azimuth - v0.azimuth),
      distanceBefore: v1.distance, distanceAfterWheel: v2.distance, distanceChanged: Math.abs(v2.distance - v1.distance),
      meanAbsDiffDrag255: +(await meanAbsDiff(base, afterDrag)).toFixed(2), meanAbsDiffWheel255: +(await meanAbsDiff(afterDrag, afterWheel)).toFixed(2),
      mixerTimeAfterOrbit: (await ev(page, () => window.__s3.info())).mixerTime,
    };
    fs.rmSync(base, { force: true });
  }
  results.env.glRenderer = results.env.glRenderer ?? last?.glRenderer;
  await browser.close();
  await mark(`end:${c.id}`);
  console.error(`case ${c.id} done +${((Date.now() - t0) / 1000).toFixed(0)}s`);
}
results.env.chrome = chromeVersion;

// ================= dispose: 10 cycles over all cases =================
await mark('begin:dispose');
{
  const { browser, page } = await launch();
  const base = await ev(page, () => { window.__s3.dispose(); const i = window.__s3.info(); return { geometries: i.geometries, textures: i.textures, programs: i.programs }; });
  const series = [];
  for (let cyc = 0; cyc < 10; cyc++) {
    for (const c of cases.models) {
      await ev(page, async (c) => { await window.__s3.load(c.id); if (c.clipFile) { await window.__s3.loadClips(c.id); window.__s3.bindClip(c.clip); } }, c);
      const during = await ev(page, () => { const i = window.__s3.info(); return { geometries: i.geometries, textures: i.textures, programs: i.programs }; });
      await ev(page, () => window.__s3.dispose());
      const after = await ev(page, () => { const i = window.__s3.info(); return { geometries: i.geometries, textures: i.textures, programs: i.programs }; });
      series.push({ cycle: cyc + 1, id: c.id, during, after });
    }
  }
  const afterMax = { geometries: Math.max(...series.map((s) => s.after.geometries)), textures: Math.max(...series.map((s) => s.after.textures)) };
  const afterMin = { geometries: Math.min(...series.map((s) => s.after.geometries)), textures: Math.min(...series.map((s) => s.after.textures)) };
  const duringMax = (cyc, k) => Math.max(...series.filter((s) => s.cycle === cyc).map((s) => s.during[k]));
  const prog1 = Math.max(...series.filter((s) => s.cycle === 1).map((s) => s.during.programs));
  const progLast = Math.max(...series.filter((s) => s.cycle === 10).map((s) => s.during.programs));
  const progAfter = series.map((s) => s.after.programs);
  const warmBaseline = series[0].after; // first-ever dispose; three leaves one internal texture behind once a textured material has been drawn
  results.dispose = { baseline: base, warmBaseline, cycles: 10, loads: series.length, afterDisposeMax: afterMax, afterDisposeMin: afterMin, duringMaxCycle1: { geometries: duringMax(1, 'geometries'), textures: duringMax(1, 'textures') }, duringMaxCycle10: { geometries: duringMax(10, 'geometries'), textures: duringMax(10, 'textures') }, programsDuringCycle1Max: prog1, programsDuringCycle10Max: progLast, programsAfterDispose: { min: Math.min(...progAfter), max: Math.max(...progAfter) },
    strictPassVsEmptyBaseline: afterMax.geometries <= base.geometries && afterMax.textures <= base.textures, pass: afterMax.geometries <= base.geometries && afterMax.textures <= warmBaseline.textures && afterMin.textures === afterMax.textures && duringMax(10, 'textures') <= duringMax(1, 'textures') && duringMax(10, 'geometries') <= duringMax(1, 'geometries') && progLast <= prog1, series };
  await browser.close();
}
await mark('end:dispose');

// ================= security + encoding (raw curl against the emulator) =================
await mark('begin:security');
const curl = (urlPath, extra = []) => {
  const r = spawnSync('curl', ['-s', '-o', '-', '-w', '\n%{http_code}', '--path-as-is', '-H', 'Host: pack.localhost', ...extra, `http://127.0.0.1:${port}${urlPath}`], { encoding: 'buffer', maxBuffer: 64 << 20 });
  const buf = r.stdout; const nl = buf.lastIndexOf(0x0a);
  return { status: +buf.subarray(nl + 1).toString(), body: buf.subarray(0, nl) };
};
const kk = 'kaykit/KayKit%20Adventurers%202.0/Characters/gltf/Knight.glb';
const probes = [
  ['..', `/kaykit/..`], ['../etc/passwd', `/kaykit/../../etc/passwd`], ['%2e%2e', `/kaykit/%2e%2e/%2e%2e/etc/passwd`], ['%2E%2e/', `/kaykit/%2E%2e/%2E%2e/etc/passwd`],
  ['..%2f', `/kaykit/..%2f..%2fetc%2fpasswd`], ['%5c..', `/kaykit/%5c..%5c..%5cetc%5cpasswd`], ['/etc/passwd', `/etc/passwd`], ['C:%5cWindows', `/kaykit/C:%5cWindows%5cwin.ini`],
  ['C: raw', `/kaykit/C:/Windows/win.ini`], ['%5c%5cserver%5cshare', `/kaykit/%5c%5cserver%5cshare%5cx`], ['//x/y', `//x/y`], ['kaykit//x', `/kaykit//x`], ['%00', `/kaykit/%00`],
  ['NUL in name', `/${kk}%00.png`], ['unknown pack', `/nopack/x.glb`], ['no file', `/kaykit/`], ['double-encoded dots', `/kaykit/%252e%252e/x`], ['ADS ::$DATA', `/${kk}::$DATA`],
  ['symlink file escape', `/sec/link.png`], ['symlink dir escape', `/sec/linkdir/secret.png`], ['dir', `/kaykit/KayKit%20Adventurers%202.0`], ['unknown ext', `/kaykit/KayKit%20Adventurers%202.0/Characters/gltf/../x.txt`],
];
results.security.probes = probes.map(([label, p]) => { const r = curl(p); return { label, path: p, status: r.status, pass: r.status !== 200 }; });
const ok1 = curl('/sec/ok.png'), ok2 = curl('/sec/Sub%20Dir%202.0/a%20b.c.png');
results.security.controls = { 'sec/ok.png': ok1.status, 'sec/Sub Dir 2.0/a b.c.png': ok2.status, bodyOk: ok1.body.toString() === 'OK' && ok2.body.toString() === 'DOTS' };
const post = spawnSync('curl', ['-s', '-o', '/dev/null', '-w', '%{http_code}', '-X', 'POST', '-H', 'Host: pack.localhost', `http://127.0.0.1:${port}/${kk}`], { encoding: 'utf8' }).stdout;
const head = spawnSync('curl', ['-s', '-I', '-H', 'Host: pack.localhost', `http://127.0.0.1:${port}/${kk}`], { encoding: 'utf8' }).stdout;
results.security.methods = { POST: +post, HEAD: head.split('\r\n')[0], headHeaders: head.split('\r\n').filter((l) => /^(content-type|content-length|access-control-allow-origin)/i.test(l)) };
const cors = spawnSync('curl', ['-s', '-D', '-', '-o', '/dev/null', '-H', 'Host: pack.localhost', '-H', `Origin: ${TAURI}`, `http://127.0.0.1:${port}/${kk}`], { encoding: 'utf8' }).stdout;
results.security.corsHeader = (cors.match(/access-control-allow-origin: (.*)/i) ?? [])[1]?.trim();
results.security.pass = results.security.probes.every((p) => p.pass) && ok1.status === 200 && ok2.status === 200 && results.security.controls.bodyOk && +post === 405 && results.security.corsHeader === TAURI;

// encoding: every test-set file, byte-identical (spaces and dots appear in pack and folder names)
const files = [];
for (const m of cases.models) for (const f of [m.file, ...(m.companions ?? []), ...(m.clipFile ? [m.clipFile.file] : [])]) files.push(f);
results.encoding.files = files.map((f) => {
  const r = curl(`/${f.pack}/${f.path.split('/').map(encodeURIComponent).join('/')}`);
  const sha = crypto.createHash('sha256').update(r.body).digest('hex');
  return { path: f.path, status: r.status, bytes: r.body.length, sha256Match: sha === f.sha256, pass: r.status === 200 && sha === f.sha256 };
});
results.encoding.pass = results.encoding.files.every((f) => f.pass);
await mark('end:security');

// ================= shared selftest, in the emulator =================
await mark('begin:selftest');
{
  const { browser, page } = await launch(`${TAURI}/?selftest=1`);
  await page.waitForFunction(() => window.__selftestResult !== undefined, null, { timeout: 150000 });
  results.selftest = await page.evaluate(() => window.__selftestResult);
  fs.writeFileSync(path.join(outDir, 'selftest-emu.json'), JSON.stringify(results.selftest, null, 1));
  await browser.close();
}
await mark('end:selftest');
emu.kill(); await diffBrowser.close();
await new Promise((r) => setTimeout(r, 300));

// ================= requests.ndjson analysis =================
const lines = fs.readFileSync(logPath, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
let cur = null; const perCase = {};
for (const l of lines) {
  if (l.mark) { l.mark = decodeURIComponent(l.mark); if (l.mark.startsWith('begin:')) cur = l.mark.slice(6); else if (l.mark.startsWith('end:')) cur = null; continue; }
  if (cur && l.host === 'pack.localhost') (perCase[cur] ??= []).push(l);
}
const dec = (p) => decodeURIComponent(p.split('?')[0]);
for (const c of cases.models) {
  const reqs = perCase[c.id] ?? [];
  const expected = [c.file, ...(c.companions ?? []), ...(c.clipFile ? [c.clipFile.file] : [])].map((f) => `/${f.pack}/${f.path}`);
  const seen = new Set(reqs.map((r) => dec(r.path)));
  const sizes = Object.fromEntries([c.file, ...(c.companions ?? []), ...(c.clipFile ? [c.clipFile.file] : [])].map((f) => [`/${f.pack}/${f.path}`, fs.statSync(path.join(assets, cases.packs[f.pack], f.path)).size]));
  const shortBodies = reqs.filter((r) => r.status === 200 && r.method === 'GET' && sizes[dec(r.path)] !== undefined && r.bytes !== sizes[dec(r.path)]).length;
  results.companions[c.id] = { shortBodies, expected, missing: expected.filter((e) => !seen.has(e)), requests: reqs.length, ge400: reqs.filter((r) => r.status >= 400).length, range: reqs.filter((r) => r.range).length, extraPaths: [...seen].filter((s) => !expected.includes(s)) };
}
const modelReqs = Object.values(perCase).flat();
const dispReqs = perCase.dispose ?? [];
results.companions.total = { packRequestsInModelAndDisposeSections: Object.entries(perCase).filter(([k]) => !['security', 'selftest'].includes(k)).reduce((a, [, v]) => a + v.length, 0), ge400: Object.entries(perCase).filter(([k]) => !['security', 'selftest'].includes(k)).flatMap(([, v]) => v).filter((r) => r.status >= 400).length, rangeAnywhere: lines.filter((l) => l.range).length };
const bad = consoleLog.filter((m) => (m.type !== 'requestfailed' && /CORS|Content Security Policy|violates|blocked/i.test(m.text)) || (m.type === 'requestfailed' && !/ERR_ABORTED/.test(m.text)) || m.type === 'pageerror');
const aborted = consoleLog.filter((m) => m.type === 'requestfailed' && /ERR_ABORTED/.test(m.text));
results.console = { total: consoleLog.length, cspOrCorsOrFailures: bad.slice(0, 20), cspOrCorsOrFailuresCount: bad.length, playwrightErrAborted: { count: aborted.length, urls: [...new Set(aborted.map((m) => decodeURIComponent(m.text.split(' ')[0]).replace('http://pack.localhost/', '')))].slice(0, 12), note: 'requestfailed ERR_ABORTED on fetches whose server log shows 200 with the full body; loaders parsed them; unexplained, not a CSP/CORS error' }, noTargetNode: consoleLog.filter((m) => /No target node found/.test(m.text)).length,
  warningsSample: [...new Set(consoleLog.filter((m) => m.type === 'warning' || m.type === 'error').map((m) => m.text.slice(0, 200)))].slice(0, 15) };
results.env = { ...results.env, node: process.version, three: '0.187.0', playwrightCore: '1.63.0', csp: argv.csp ?? 'emu-server default (WP proposal)', packBase: PACK, pageOrigin: TAURI, wallSeconds: +((Date.now() - t0) / 1000).toFixed(0) };

// ================= verdicts =================
const R = results.rows;
const allOk = cases.models.every((c) => results.loads[c.id]?.status === 'ok');
R.loads = allOk ? 'pass' : 'fail';
R.companions = cases.models.every((c) => results.companions[c.id].missing.length === 0 && results.companions[c.id].shortBodies === 0) && results.companions.total.ge400 === 0 && results.companions.total.rangeAnywhere === 0 && results.console.cspOrCorsOrFailuresCount === 0 ? 'pass' : 'fail';
const knights = ['knight-glb', 'knight-fbx'];
R.clipBinds = knights.every((k) => results.clips[k]?.bind?.status === 'ok' && results.clips[k].bind.noTargetWarnings === 0 && results.clips[k].bind.unresolvedTracks === 0 && results.clips[k].jointSetsEqual) && results.console.noTargetNode === 0 ? 'pass' : 'fail';
R.clipPlays = knights.every((k) => { const c = results.clips[k]; return c?.delta && Object.values(c.delta.picked).every((p) => p && +p.maxAbsDelta > 1e-3) && c.play.advanced >= 1.5; }) ? 'pass' : 'fail';
R.orbit = cases.models.every((c) => { const o = results.orbit[c.id]; return o && o.azimuthDelta > 0.3 && o.distanceChanged > 1e-6 && o.meanAbsDiffDrag255 > 2; }) ? 'pass' : 'fail';
R.dispose = results.dispose.pass ? 'pass' : 'fail';
R.security = results.security.pass ? 'pass' : 'fail';
R.encoding = results.encoding.pass ? 'pass' : 'fail';
fs.writeFileSync(path.join(outDir, 'results.json'), JSON.stringify(results, null, 1));
console.error('rows', JSON.stringify(R), 'wall', results.env.wallSeconds);
process.exit(0);
