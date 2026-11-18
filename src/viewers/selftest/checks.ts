// The protocol self-test (S3's checks, run inside the real UI): loads, a 200 px drag rotates, a clip
// plays, the protocol answers hostile paths with the §3 statuses, and `location.origin`. Runs against
// whichever backend is active (mock, bridge, Tauri); probes are skipped for the mock.
import type * as THREE from "three";
import type { AssetView } from "../../api/types";
import type { Backend } from "../../api/backend";
import { buildGlb, glbToEmbeddedGltf } from "../fixtures/glb";
import { disposeObject } from "../model/dispose";
import { ModelEngine } from "../model/engine";
import { parseModel } from "../model/parsers";
import { PROBES, UNKNOWN_PACK_PROBE, probeBase, probeUrl } from "./probes";
import { viewerUrl } from "../urls";

export type Status = "pass" | "fail" | "skip";
export interface Check {
  name: string;
  status: Status;
  detail: string;
  ms: number;
  data?: unknown;
}
export interface SelfTestResult {
  startedAt: string;
  finishedAt: string;
  origin: string;
  href: string;
  userAgent: string;
  backend: string;
  glRenderer: string | null;
  checks: Check[];
  summary: { pass: number; fail: number; skip: number };
}

export async function glRenderer(): Promise<string | null> {
  try {
    const gl = document.createElement("canvas").getContext("webgl2") ?? document.createElement("canvas").getContext("webgl");
    if (!gl) return null;
    const ext = gl.getExtension("WEBGL_debug_renderer_info");
    return String(ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER));
  } catch {
    return null;
  }
}

async function findSamples(b: Backend): Promise<{ model?: AssetView; rigged?: AssetView; image?: AssetView; sheet?: AssetView; audio?: AssetView; font?: AssetView }> {
  const out: Awaited<ReturnType<typeof findSamples>> = {};
  const { generation, rows } = await b.search({ query: "", filters: { status: "active" } });
  const take = Array.from(rows.slice(0, 4000));
  // spread the probes over the result so one pack does not hide the other kinds
  const picks = take.filter((_, i) => i % Math.max(1, Math.floor(take.length / 240)) === 0).slice(0, 240);
  for (let i = 0; i < picks.length; i += 100) {
    const { cards } = await b.getCards(generation, picks.slice(i, i + 100));
    for (const c of cards) {
      const want = c.media === "model" ? (c.rigged && c.animated ? "rigged" : "model") : c.kind === "sheet" ? "sheet" : c.media === "image" ? "image" : c.media === "audio" ? "audio" : c.kind === "font" ? "font" : null;
      if (!want || out[want]) continue;
      const v = await b.getAssetView(c.id);
      if (v.viewer.kind !== "none" && v.viewer.main) out[want] = v;
      if (out.model && out.rigged && out.image && out.sheet && out.audio && out.font) return out;
    }
  }
  return out;
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

export async function runSelfTest(b: Backend, host: HTMLElement, onUpdate: (c: Check[]) => void): Promise<SelfTestResult> {
  const startedAt = new Date().toISOString();
  const checks: Check[] = [];
  const add = async (name: string, fn: () => Promise<{ status?: Status; detail: string; data?: unknown }>) => {
    const t0 = performance.now();
    let c: Check;
    try {
      const r = await fn();
      c = { name, status: r.status ?? "pass", detail: r.detail, data: r.data, ms: Math.round(performance.now() - t0) };
    } catch (e) {
      c = { name, status: "fail", detail: e instanceof Error ? e.message : String(e), ms: Math.round(performance.now() - t0) };
    }
    checks.push(c);
    onUpdate([...checks]);
    return c;
  };

  await add("origin", async () => ({ detail: `location.origin = ${location.origin}`, data: { origin: location.origin, protocol: location.protocol } }));
  const gl = await glRenderer();
  await add("webgl", async () => (gl ? { detail: gl } : { status: "fail", detail: "No WebGL context" }));

  let samples: Awaited<ReturnType<typeof findSamples>> = {};
  await add("sample assets", async () => {
    samples = await findSamples(b);
    const found = Object.keys(samples);
    return { status: samples.model || samples.rigged ? "pass" : "fail", detail: `found: ${found.join(", ") || "none"}` };
  });

  const modelView = samples.rigged ?? samples.model;
  const canvas = document.createElement("canvas");
  canvas.width = 640;
  canvas.height = 640;
  canvas.style.cssText = "width:320px;height:320px;border-radius:8px;display:block";
  host.replaceChildren(canvas);
  let engine: ModelEngine | null = null;
  try {
    engine = new ModelEngine(canvas);
    engine.resize(320, 320, 2);
  } catch (e) {
    await add("3D engine", async () => ({ status: "fail", detail: String(e) }));
  }
  const modelUrl = modelView?.viewer.main ? viewerUrl(modelView.viewer.main, "model") : null;
  const format = b.kind === "mock" ? "glb" : (modelView?.viewer.format ?? "glb");
  let loaded = false;
  if (engine && modelUrl) {
    await add("model loads", async () => {
      const info = await engine!.load(modelUrl, format);
      loaded = true;
      return { status: info.triangles > 0 && !info.failed.length ? "pass" : "fail", detail: `${modelView!.detail.name}: ${info.triangles} tris, ${info.joints} joints, ${info.ownClips.length} own clips, ${info.failed.length} failed companions`, data: info };
    });
  } else await add("model loads", async () => ({ status: "skip", detail: "no model asset in this catalog" }));

  if (engine && loaded) {
    await add("drag rotates (200 px)", async () => {
      const before = engine!.view().azimuth;
      const el = engine!.canvas;
      // Synthetic pointer ids are not "active", so pointer capture would throw; the drag itself is real input handling.
      el.setPointerCapture = () => {};
      el.releasePointerCapture = () => {};
      const fire = (type: string, x: number) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 7, pointerType: "mouse", button: 0, buttons: type === "pointerup" ? 0 : 1, clientX: x, clientY: 100, isPrimary: true }));
      try {
        fire("pointerdown", 100);
        for (let x = 100; x <= 300; x += 20) fire("pointermove", x);
        fire("pointerup", 300);
      } catch (e) {
        return { status: "fail", detail: `pointer events failed: ${e}` };
      }
      engine!.render();
      const after = engine!.view().azimuth;
      return { status: Math.abs(after - before) > 0.05 ? "pass" : "fail", detail: `azimuth ${before.toFixed(3)} -> ${after.toFixed(3)}` };
    });

    await add("clip plays", async () => {
      const own = engine!.session.ownClips;
      let report = own.length ? engine!.playOwn(own[0].name) : null;
      let label = own[0]?.name ?? "";
      if (!report && modelView?.viewer.rig) {
        const src = (await b.compatibleClips(modelView.detail.id))[0];
        if (src?.clips[0]) {
          report = await engine!.playShared(viewerUrl(src.main, "clips"), b.kind === "mock" ? "glb" : src.format, src.clips[0]);
          label = `${src.clips[0]} (from ${src.name})`;
        }
      }
      if (!report) return { status: "skip", detail: "model has no clip and no compatible clip file" };
      engine!.pause();
      const bones: THREE.Object3D[] = [];
      engine!.session.model!.traverse((o) => (o as THREE.Bone).isBone && bones.push(o));
      const snap = () => bones.flatMap((bn) => bn.matrixWorld.elements.slice());
      engine!.setTime(0);
      const a = snap();
      engine!.setTime(Math.max(0.1, report.duration / 2));
      const c = snap();
      const delta = Math.max(0, ...a.map((v, i) => Math.abs(v - c[i])));
      engine!.setTime(0);
      engine!.play();
      const t0 = engine!.time;
      await sleep(1200);
      const advanced = engine!.time - t0;
      engine!.pause();
      const ok = report.unbound.length === 0 && delta > 1e-3 && advanced > 0.2;
      return { status: ok ? "pass" : "fail", detail: `${label}: ${report.tracks} tracks, ${report.unbound.length} unbound, pose delta ${delta.toFixed(3)}, mixer advanced ${advanced.toFixed(2)} s in 1.2 s`, data: report };
    });

    await add("dispose returns memory", async () => {
      const base = engine!.memory();
      for (let i = 0; i < 3; i++) {
        await engine!.load(modelUrl!, format);
      }
      engine!.session.dispose();
      engine!.render();
      const after = engine!.memory();
      return { status: after.geometries <= base.geometries && after.textures <= base.textures ? "pass" : "fail", detail: `geometries ${base.geometries} -> ${after.geometries}, textures ${base.textures} -> ${after.textures} after 3 reloads`, data: { base, after } };
    });
  }
  engine?.dispose();
  host.replaceChildren();

  for (const [key, label] of [["image", "image decodes"], ["sheet", "sheet decodes"]] as const) {
    const v = samples[key];
    await add(label, async () => {
      if (!v?.viewer.main) return { status: "skip", detail: `no ${key} asset` };
      const url = viewerUrl(v.viewer.main, key);
      const im = new Image();
      im.crossOrigin = "anonymous";
      im.src = url;
      await im.decode();
      return { detail: `${v.detail.name}: ${im.naturalWidth} x ${im.naturalHeight}`, data: { grid: v.viewer.grid } };
    });
  }
  await add("audio decodes", async () => {
    const v = samples.audio;
    if (!v?.viewer.main) return { status: "skip", detail: "no audio asset" };
    const r = await fetch(viewerUrl(v.viewer.main, "audio"));
    if (!r.ok) return { status: "fail", detail: `HTTP ${r.status}` };
    const ctx = new AudioContext();
    try {
      const d = await ctx.decodeAudioData(await r.arrayBuffer());
      return { detail: `${v.detail.name}: ${d.duration.toFixed(2)} s, ${d.sampleRate} Hz, ${d.numberOfChannels} ch` };
    } finally {
      void ctx.close();
    }
  });

  // M2: a glTF whose buffer is a `data:` URI (the desktop CSP needs `data:` in connect-src).
  await add("embedded glTF loads", async () => {
    const url = URL.createObjectURL(new Blob([glbToEmbeddedGltf(buildGlb({ clips: ["Sway"] }))], { type: "model/gltf+json" }));
    try {
      const r = await parseModel("gltf", url);
      let tris = 0;
      r.root.traverse((o) => {
        const g = (o as THREE.Mesh).geometry;
        if (g) tris += (g.index?.count ?? g.attributes.position?.count ?? 0) / 3;
      });
      disposeObject(r.root);
      return { status: tris > 0 && r.failed.length === 0 ? "pass" : "fail", detail: `${tris} tris, ${r.animations.length} clips, ${r.failed.length} failed companions` };
    } finally {
      URL.revokeObjectURL(url);
    }
  });

  // M1: a font face from the pack protocol (the desktop CSP needs pack in font-src).
  await add("font loads", async () => {
    const v = samples.font;
    if (!v?.viewer.main) return { status: "skip", detail: "no font asset" };
    if (b.kind === "mock") return { status: "skip", detail: "the mock backend has no pack protocol" };
    const face = new FontFace("assetarium-selftest-font", `url("${b.packUrl(v.viewer.main)}")`);
    await face.load();
    return { status: face.status === "loaded" ? "pass" : "fail", detail: `${v.detail.name}: ${face.status}` };
  });

  const first = Object.values(samples).find((v) => v?.viewer.main)?.viewer.main;
  if (b.kind === "mock" || !first) {
    await add("protocol probes", async () => ({ status: "skip", detail: b.kind === "mock" ? "the mock backend has no pack protocol" : "no pack file to probe against" }));
  } else {
    const base = probeBase(b.packUrl(first), first.packPath);
    await add("protocol probes", async () => {
      const rows = [] as { path: string; expected: number; status: number; layer: string }[];
      for (const p of [...PROBES, UNKNOWN_PACK_PROBE]) {
        let status = 0;
        try {
          status = (await fetch(probeUrl(base, p))).status;
        } catch {
          status = 0;
        }
        rows.push({ path: p.path, expected: p.expected, status, layer: p.layer });
      }
      const bad = rows.filter((r) => r.status !== r.expected);
      return { status: bad.length ? "fail" : "pass", detail: bad.length ? `${bad.length}/${rows.length} differ: ${bad.map((r) => `${r.path} ${r.status} (want ${r.expected})`).join("; ")}` : `${rows.length}/${rows.length} answered as expected`, data: rows };
    });
    await add("a pack file is served", async () => {
      const r = await fetch(b.packUrl(first));
      return { status: r.ok ? "pass" : "fail", detail: `HTTP ${r.status}, ${r.headers.get("content-type") ?? "no content-type"}, ACAO ${r.headers.get("access-control-allow-origin") ?? "none"}` };
    });
  }

  const summary = { pass: checks.filter((c) => c.status === "pass").length, fail: checks.filter((c) => c.status === "fail").length, skip: checks.filter((c) => c.status === "skip").length };
  return { startedAt, finishedAt: new Date().toISOString(), origin: location.origin, href: location.href, userAgent: navigator.userAgent, backend: b.kind, glRenderer: gl, checks, summary };
}
