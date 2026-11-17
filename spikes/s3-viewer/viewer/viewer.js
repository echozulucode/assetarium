// WP-S3 viewer: three.js loading glb / gltf / fbx / obj(+mtl) through the `pack` protocol.
// Exposes window.__s3 = { ready, cases, packBase, load, loadClips, bindClip, setTime, jointMatrices,
//                         play, render, view, info, dispose, selftest }
import * as THREE from 'three';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { FBXLoader } from 'three/addons/loaders/FBXLoader.js';
import { OBJLoader } from 'three/addons/loaders/OBJLoader.js';
import { MTLLoader } from 'three/addons/loaders/MTLLoader.js';

const qs = new URLSearchParams(location.search);
const httpLike = location.protocol === 'http:' || location.protocol === 'https:';
// Tauri 2: Windows serves http(s)://<scheme>.localhost, Linux/macOS serve <scheme>://localhost
export const packBase = qs.get('packBase') ?? (httpLike && location.hostname.endsWith('localhost') ? `${location.protocol}//pack.localhost` : 'pack://localhost');
export const packUrl = (pack, rel) => `${packBase}/${pack}/${rel.split('/').map(encodeURIComponent).join('/')}`;

const warnings = [];
for (const k of ['warn', 'error']) {
  const o = console[k].bind(console);
  console[k] = (...a) => { warnings.push(`${k}: ${a.map(String).join(' ')}`); o(...a); };
}
window.addEventListener('securitypolicyviolation', (e) => warnings.push(`csp: ${e.violatedDirective} blocked ${e.blockedURI}`));

const W = 640, H = 640;
const renderer = new THREE.WebGLRenderer({ antialias: true });
renderer.setPixelRatio(1);
renderer.setSize(W, H, false);
document.body.appendChild(renderer.domElement);
const scene = new THREE.Scene();
scene.background = new THREE.Color(0x2a2d34);
scene.add(new THREE.HemisphereLight(0xffffff, 0x556070, 1.6));
const sun = new THREE.DirectionalLight(0xffffff, 2.2); sun.position.set(3, 5, 4); scene.add(sun);
const camera = new THREE.PerspectiveCamera(40, W / H, 0.01, 1000);
camera.position.set(0, 1, 3);
const controls = new OrbitControls(camera, renderer.domElement);
controls.enableDamping = false;
const gl = renderer.getContext();
const dbg = gl.getExtension('WEBGL_debug_renderer_info');
const glRenderer = dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);

function render() { renderer.render(scene, camera); }
function sync() { gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4)); }
controls.addEventListener('change', render);

const st = { model: null, id: null, mixer: null, action: null, clips: [], clipScene: null, ownClips: [] };

const sanitize = (n) => THREE.PropertyBinding.sanitizeNodeName(n);
async function readJson(u) { const r = await fetch(u); if (!r.ok) throw new Error(`${r.status} ${u}`); return r.json(); }
const ready = (async () => {
  const cases = await readJson('/cases.json');
  window.__s3.cases = cases;
  return true;
})();

function trackNodes(clip) { return [...new Set(clip.tracks.map((t) => THREE.PropertyBinding.parseTrackName(t.name).nodeName))]; }
function boneNames(root) {
  const s = new Set();
  root.traverse((o) => { if (o.isSkinnedMesh) o.skeleton.bones.forEach((b) => s.add(b.name)); if (o.isBone) s.add(o.name); });
  return [...s];
}
function countTris(root) {
  let t = 0;
  root.traverse((o) => { if (o.isMesh) { const g = o.geometry; t += (g.index ? g.index.count : g.attributes.position.count) / 3; } });
  return t;
}
function instrument(manager) {
  const o = { pending: 0, requested: [], failed: [] };
  const s = manager.itemStart.bind(manager), e = manager.itemEnd.bind(manager);
  manager.itemStart = (u) => { o.pending++; o.requested.push(u); s(u); };
  manager.itemEnd = (u) => { o.pending--; e(u); };
  manager.onError = (u) => o.failed.push(u);
  o.idle = async (timeout = 20000) => {
    const t0 = performance.now();
    while (o.pending > 0 && performance.now() - t0 < timeout) await new Promise((r) => setTimeout(r, 0));
    return o.pending === 0;
  };
  return o;
}

async function parseByFormat(format, url, manager) {
  if (format === 'glb' || format === 'gltf') {
    const g = await new GLTFLoader(manager).loadAsync(url);
    return { root: g.scene, animations: g.animations };
  }
  if (format === 'fbx') {
    const f = await new FBXLoader(manager).loadAsync(url);
    return { root: f, animations: f.animations };
  }
  if (format === 'obj') {
    const text = await new THREE.FileLoader(manager).loadAsync(url);
    const m = /^\s*mtllib\s+(.+?)\s*$/m.exec(text);
    const loader = new OBJLoader(manager);
    if (m) {
      const mtlUrl = new URL(m[1].split('/').map(encodeURIComponent).join('/'), url).href;
      const mats = await new MTLLoader(manager).loadAsync(mtlUrl);
      mats.preload();
      loader.setMaterials(mats);
    }
    return { root: loader.parse(text), animations: [] };
  }
  throw new Error('unknown format ' + format);
}

function fit(root) {
  const box = new THREE.Box3().setFromObject(root);
  const sph = box.getBoundingSphere(new THREE.Sphere());
  const r = Math.max(sph.radius, 1e-6);
  const d = (r / Math.sin(THREE.MathUtils.degToRad(camera.fov / 2))) * 1.05;
  camera.near = d / 200; camera.far = d * 50; camera.updateProjectionMatrix();
  controls.target.copy(sph.center);
  camera.position.copy(sph.center).add(new THREE.Vector3(0.6, 0.45, 1).normalize().multiplyScalar(d));
  controls.update();
  return { center: sph.center.toArray(), radius: r };
}

function disposeObject(root) {
  root.traverse((o) => {
    o.geometry?.dispose();
    if (o.skeleton) o.skeleton.dispose();
    const ms = Array.isArray(o.material) ? o.material : o.material ? [o.material] : [];
    for (const m of ms) {
      for (const v of Object.values(m)) if (v && v.isTexture) { v.dispose(); v.image?.close?.(); }
      m.dispose();
    }
  });
}

async function load(id) {
  await ready;
  dispose();
  const c = window.__s3.cases.models.find((x) => x.id === id);
  const w0 = warnings.length;
  const url = packUrl(c.file.pack, c.file.path);
  const manager = new THREE.LoadingManager();
  const probe = instrument(manager);
  const t0 = performance.now();
  let res;
  try {
    res = await parseByFormat(c.format, url, manager);
    const idle = await probe.idle();
    const tLoad = performance.now();
    scene.add(res.root);
    st.model = res.root; st.id = id; st.ownClips = res.animations;
    const f = fit(res.root);
    render(); sync();
    const tFrame = performance.now();
    return {
      id, status: probe.failed.length ? 'companion-error' : 'ok', idle,
      loadMs: tLoad - t0, firstFrameMs: tFrame - t0, tris: countTris(res.root),
      joints: boneNames(res.root).length, ownClips: res.animations.map((a) => a.name),
      requestedByLoader: probe.requested.map((u) => decodeURIComponent(new URL(u).pathname)), failed: probe.failed, fit: f,
      warnings: warnings.slice(w0), glRenderer,
    };
  } catch (e) {
    return { id, status: 'error', error: String(e && e.message || e), warnings: warnings.slice(w0), glRenderer, requestedByLoader: probe.requested };
  }
}

async function loadClips(id) {
  const c = window.__s3.cases.models.find((x) => x.id === id);
  if (!c.clipFile) throw new Error('case has no clip file');
  const w0 = warnings.length;
  const manager = new THREE.LoadingManager(); const probe = instrument(manager);
  const t0 = performance.now();
  const res = await parseByFormat(c.clipFile.format, packUrl(c.clipFile.file.pack, c.clipFile.file.path), manager);
  await probe.idle();
  const loadMs = performance.now() - t0;
  st.clips = res.animations;
  if (st.clipScene) disposeObject(st.clipScene);
  st.clipScene = res.root;
  const rigNames = st.model ? boneNames(st.model) : [];
  const clipFileJoints = boneNames(res.root);
  const nodes = new Set(res.animations.flatMap(trackNodes));
  const rigSet = new Set(rigNames.map(sanitize));
  const cfSet = new Set(clipFileJoints.map(sanitize));
  const eq = (a, b) => a.size === b.size && [...a].every((x) => b.has(x));
  return {
    id, loadMs, clipNames: res.animations.map((a) => a.name), tris: countTris(res.root),
    rigJoints: rigSet.size, clipFileJoints: cfSet.size, jointSetsEqual: eq(rigSet, cfSet),
    rigMinusClipFile: [...rigSet].filter((x) => !cfSet.has(x)), clipFileMinusRig: [...cfSet].filter((x) => !rigSet.has(x)),
    trackNodes: nodes.size, trackNodesNotInRig: [...nodes].filter((x) => !rigSet.has(x)), requestedByLoader: probe.requested.map((u) => decodeURIComponent(new URL(u).pathname)),
    warnings: warnings.slice(w0), sampleBoneNames: clipFileJoints.slice(0, 8),
  };
}

function findClip(list, name) { return list.find((a) => a.name === name) ?? list.find((a) => a.name.endsWith('|' + name) || a.name.endsWith(name)); }

function bindClip(name, own = false) {
  const w0 = warnings.length;
  const clip = findClip(own ? st.ownClips : st.clips, name);
  if (!clip) return { status: 'no-such-clip', name };
  if (st.mixer) { st.mixer.stopAllAction(); st.mixer.uncacheRoot(st.model); }
  st.mixer = new THREE.AnimationMixer(st.model);
  st.action = st.mixer.clipAction(clip);
  st.action.play();
  st.mixer.setTime(0);
  st.model.updateMatrixWorld(true);
  const unresolved = clip.tracks.filter((t) => !THREE.PropertyBinding.findNode(st.model, THREE.PropertyBinding.parseTrackName(t.name).nodeName)).map((t) => t.name);
  return {
    status: 'ok', clip: clip.name, duration: clip.duration, tracks: clip.tracks.length, unresolvedTracks: unresolved.length,
    unresolvedSample: unresolved.slice(0, 3), warnings: warnings.slice(w0), noTargetWarnings: warnings.slice(w0).filter((x) => /No target node found/.test(x)).length,
  };
}

function setTime(t) { st.mixer.setTime(t); st.model.updateMatrixWorld(true); render(); sync(); return st.mixer.time; }

function boneByName(n) {
  let hit = null;
  st.model.traverse((o) => { if (!hit && o.isBone && (o.name === n || o.name === sanitize(n))) hit = o; });
  return hit;
}
function jointMatrices(names) {
  st.model.updateMatrixWorld(true);
  const out = {};
  const bones = [];
  st.model.traverse((o) => { if (o.isBone) bones.push(o); });
  for (const b of bones) out[b.name] = b.matrixWorld.elements.slice();
  const pick = {};
  for (const n of names ?? []) { const b = boneByName(n); pick[n] = b ? { found: b.name, m: b.matrixWorld.elements.slice() } : null; }
  return { all: out, pick };
}

function play(ms) {
  return new Promise((resolve) => {
    const clock = new THREE.Clock();
    const t0 = performance.now(), m0 = st.mixer.time; let frames = 0;
    const tick = () => {
      st.mixer.update(clock.getDelta());
      render(); frames++;
      if (performance.now() - t0 < ms) requestAnimationFrame(tick);
      else { sync(); const wall = performance.now() - t0; resolve({ wallMs: wall, frames, fps: frames / (wall / 1000), mixerStart: m0, mixerEnd: st.mixer.time, advanced: st.mixer.time - m0 }); }
    };
    requestAnimationFrame(tick);
  });
}

function view() {
  return { azimuth: controls.getAzimuthalAngle(), polar: controls.getPolarAngle(), distance: controls.getDistance() };
}
function info() {
  const m = renderer.info.memory;
  return { geometries: m.geometries, textures: m.textures, programs: renderer.info.programs?.length ?? 0, calls: renderer.info.render.calls, triangles: renderer.info.render.triangles, glRenderer, userAgent: navigator.userAgent, location: location.href, packBase, mixerTime: st.mixer?.time ?? null, warningsTotal: warnings.length };
}
function dispose() {
  if (st.mixer) { st.mixer.stopAllAction(); if (st.model) st.mixer.uncacheRoot(st.model); st.mixer = null; st.action = null; }
  if (st.model) { scene.remove(st.model); disposeObject(st.model); st.model = null; }
  if (st.clipScene) { disposeObject(st.clipScene); st.clipScene = null; }
  st.clips = []; st.ownClips = [];
  render();
}

// ---- selftest: every check except the drag (shared by emulation and the Tauri shell) ----
async function sha256Hex(buf) { const d = await crypto.subtle.digest('SHA-256', buf); return [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, '0')).join(''); }
async function selftest() {
  await ready;
  const out = { startedAt: new Date().toISOString(), info: null, models: [], hashes: [], probes: [], dispose: null };
  dispose();
  const baseline = info();
  for (const c of window.__s3.cases.models) {
    const r = { load: await load(c.id) };
    if (c.clipFile) { r.clips = await loadClips(c.id); r.bind = bindClip(c.clip); }
    else if (c.ownClip) r.bind = bindClip(c.ownClip, true);
    if (r.bind?.status === 'ok') {
      setTime(0); const a = jointMatrices(c.joints ?? []); setTime(0.5); const b = jointMatrices(c.joints ?? []);
      const d = (x, y) => Math.max(...x.map((v, i) => Math.abs(v - y[i])));
      r.delta = { allMax: Math.max(...Object.keys(a.all).map((k) => d(a.all[k], b.all[k]))), picked: Object.fromEntries(Object.keys(a.pick).map((k) => [k, a.pick[k] && b.pick[k] ? d(a.pick[k].m, b.pick[k].m) : null])) };
      r.play = await play(2000);
    }
    out.models.push({ id: c.id, ...r });
    dispose();
  }
  for (const c of window.__s3.cases.models) for (const f of [c.file, ...c.companions ?? [], ...(c.clipFile ? [c.clipFile.file] : [])]) {
    try { const r = await fetch(packUrl(f.pack, f.path)); const h = await sha256Hex(await r.arrayBuffer()); out.hashes.push({ path: f.path, status: r.status, ok: h === f.sha256 }); }
    catch (e) { out.hashes.push({ path: f.path, status: 0, ok: false, error: String(e) }); }
  }
  const k = window.__s3.cases.models[0].file;
  const base = `${packBase}/${k.pack}/`;
  for (const p of ['..%2fsecret', '%5c..%5cx', 'C:%5cWindows', '%5c%5cserver%5cshare', '%00', 'x%00.glb', '..%2f..%2f..%2fetc%2fpasswd']) {
    try { const r = await fetch(base + p); out.probes.push({ probe: p, status: r.status }); } catch (e) { out.probes.push({ probe: p, status: 0, error: String(e) }); }
  }
  const series = [];
  for (let i = 0; i < 3; i++) for (const c of window.__s3.cases.models) { await load(c.id); if (c.clipFile) { await loadClips(c.id); bindClip(c.clip); } dispose(); const m = info(); series.push({ geometries: m.geometries, textures: m.textures, programs: m.programs }); }
  out.dispose = { baseline: { geometries: baseline.geometries, textures: baseline.textures, programs: baseline.programs }, series };
  out.info = info(); out.warnings = warnings.slice(); out.finishedAt = new Date().toISOString();
  return out;
}

window.__s3 = { ready, packBase, packUrl, load, loadClips, bindClip, setTime, jointMatrices, play, render, view, info, dispose, selftest, canvas: renderer.domElement, warnings, scene, renderer };
window.__ready = true;

if (qs.get('selftest') === '1') {
  selftest().then(async (r) => {
    const json = JSON.stringify(r, null, 1);
    const inv = window.__TAURI__?.core?.invoke;
    if (inv) await inv('write_results', { json });
    document.title = 'selftest done';
    window.__selftestResult = r;
  });
}
