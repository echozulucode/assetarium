// WP-S2 B-emu driver: static server + headless Chrome (SwiftShader) + three.js GLTFLoader.
// node render.mjs --sample S --root R --cpu work/cpu --out work/three --timings T --mode warm|cold [--limit N]
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { chromium } from 'playwright-core';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const argv = Object.fromEntries(process.argv.slice(2).reduce((a, x, i, r) => (x.startsWith('--') ? [...a, [x.slice(2), r[i + 1] && !r[i + 1].startsWith('--') ? r[i + 1] : '1']] : a), []));
const root = argv.root ?? '/mnt/user-data/uploads/game-assets';
const outDir = argv.out ?? 'work/three';
const cpuDir = argv.cpu ?? 'work/cpu';
const mode = argv.mode ?? 'warm';
const iters = +(argv.iters ?? 5), discard = +(argv.discard ?? 1);
const sample = JSON.parse(fs.readFileSync(argv.sample ?? 'out/sample.json', 'utf8'));
let models = sample.models;
if (argv.limit) models = models.slice(0, +argv.limit);
if (argv.ids) { const s = new Set(argv.ids.split(',').map(Number)); models = models.filter((m) => s.has(m.id)); }
fs.mkdirSync(outDir, { recursive: true });

const threeDir = path.join(here, 'node_modules', 'three');
const mime = { '.js': 'text/javascript', '.mjs': 'text/javascript', '.html': 'text/html', '.png': 'image/png', '.glb': 'model/gltf-binary', '.gltf': 'model/gltf+json', '.bin': 'application/octet-stream' };
const server = http.createServer((req, res) => {
  try {
    const u = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    let file;
    if (u === '/') file = path.join(here, 'page.html');
    else if (u.startsWith('/three/')) file = path.join(threeDir, u.slice(7));
    else if (u.startsWith('/files/')) file = path.join(root, u.slice(7));
    else { res.writeHead(404).end(); return; }
    const rel = u.startsWith('/files/') ? path.relative(root, file) : '';
    if (rel.startsWith('..')) { res.writeHead(403).end(); return; }
    const d = fs.readFileSync(file);
    res.writeHead(200, { 'content-type': mime[path.extname(file)] ?? 'application/octet-stream', 'cache-control': 'no-store' }).end(d);
  } catch (e) { res.writeHead(404).end(); }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

const chromeArgs = ['--no-sandbox', '--headless=new', '--use-angle=swiftshader', '--use-gl=angle', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist',
  '--renderer-process-limit=1', '--disable-background-timer-throttling', '--disable-renderer-backgrounding', '--disable-dev-shm-usage'];
async function launch() {
  const browser = await chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: chromeArgs });
  const page = await browser.newPage();
  page.on('pageerror', (e) => console.error('pageerror', e.message));
  await page.goto(`http://127.0.0.1:${port}/`);
  await page.waitForFunction('window.__ready === true', null, { timeout: 60000 });
  return { browser, page };
}
const median = (v) => { const s = [...v].sort((a, b) => a - b); return s[Math.floor(s.length / 2)]; };
const header = 'renderer,mode,ss,id,pack,stratum,path,status,tris,parse_ms,render_ms,enc_png_ms,enc_webp_ll_ms,enc_webp_q80_ms,total_ms,png_b,webp_ll_b,webp_q80_b,wall_ms,maxrss_kb,note\n';
const tpath = argv.timings;
if (tpath && !fs.existsSync(tpath)) fs.writeFileSync(tpath, header);
const emit = (s) => tpath && fs.appendFileSync(tpath, s + '\n');

function camFor(id) {
  try { const j = JSON.parse(fs.readFileSync(path.join(cpuDir, String(id).padStart(3, '0') + '.json'), 'utf8')); return j.status === 'ok' ? j.cam : null; } catch { return null; }
}
async function one(page, m, it, dsc, wantPng) {
  return page.evaluate((a) => window.runModel(a), { path: m.path, files: m.files, cam: camFor(m.id), iters: it, discard: dsc, wantPng });
}
function record(m, r, wall, modeName) {
  const prefix = `three,${modeName},2,${m.id},${m.pack},${m.stratum},"${m.path}"`;
  if (r.status !== 'ok') { emit(`${prefix},placeholder,,,,,,,,,,,${wall ?? ''},,"${String(r.reason).replace(/"/g, "'")}"`); return; }
  const t = r.times, c = (k) => median(t.map((x) => x[k]));
  const [pa, re, pn, wl, wq] = [c('parse'), c('render'), c('png'), c('wll'), c('wq')];
  emit(`${prefix},ok,${r.tris},${pa.toFixed(3)},${re.toFixed(3)},${pn.toFixed(3)},${wl.toFixed(3)},${wq.toFixed(3)},${(pa + re + pn + wl + wq).toFixed(3)},${r.png_b},${r.wll_b},${r.wq_b},${wall ? wall.toFixed(3) : ''},,`);
}
function writeOut(m, r) {
  const stem = String(m.id).padStart(3, '0');
  if (r.status === 'ok') {
    fs.writeFileSync(path.join(outDir, stem + '.png'), Buffer.from(r.png, 'base64'));
    fs.writeFileSync(path.join(outDir, stem + '.json'), JSON.stringify({ id: m.id, path: m.path, status: 'ok', tris: r.tris, aabb_min: r.aabb_min, aabb_max: r.aabb_max, cam: r.cam }));
  } else {
    fs.writeFileSync(path.join(outDir, stem + '.json'), JSON.stringify({ id: m.id, path: m.path, status: 'placeholder', reason: r.reason }));
  }
}

let fails = 0; const t0 = Date.now();
if (mode === 'warm') {
  const { browser, page } = await launch();
  console.error('info', JSON.stringify(await page.evaluate(() => window.getInfo())));
  for (const m of models) {
    let r;
    try { r = await one(page, m, iters, discard, true); } catch (e) { r = { status: 'placeholder', reason: 'driver: ' + e.message }; }
    if (r.status !== 'ok') fails++;
    writeOut(m, r); record(m, r, null, 'warm');
  }
  await browser.close();
} else {
  for (const m of models) {
    const t = performance.now();
    let r;
    try {
      const { browser, page } = await launch();
      r = await one(page, m, 1, 0, true);
      const wall = performance.now() - t;
      await browser.close();
      if (r.status !== 'ok') fails++;
      writeOut(m, r); record(m, r, wall, 'cold');
      continue;
    } catch (e) { r = { status: 'placeholder', reason: 'driver: ' + e.message }; fails++; writeOut(m, r); record(m, r, performance.now() - t, 'cold'); }
  }
}
server.close();
console.error(`done mode=${mode} models=${models.length} failures=${fails} wall=${((Date.now() - t0) / 1000).toFixed(1)}s`);
