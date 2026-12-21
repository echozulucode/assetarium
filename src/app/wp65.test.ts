// @vitest-environment node
// WP-65 unit tests: desktop config (CSP, capabilities), the bridge base, the thumbnail retry and
// viewport helpers, the three.js URL filter and the embedded-glTF fixture.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { bridgeBase } from "../api/bridge";
import { retryUrl } from "../lib/thumbRetry";
import { viewportLists } from "../lib/viewport";
import { buildGlb, glbToEmbeddedGltf } from "../viewers/fixtures/glb";
import { BLOCKED_URL, allowedUrl, guardedManager } from "../viewers/model/parsers";

const conf = JSON.parse(readFileSync(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8")) as { app: { security: { csp: string } } };
const directive = (name: string): string[] =>
  conf.app.security.csp
    .split(";")
    .map((d) => d.trim().split(/\s+/))
    .find((d) => d[0] === name)
    ?.slice(1) ?? [];

describe("desktop config", () => {
  it("CSP lets fonts load from the pack protocol (M1)", () => {
    expect(directive("font-src")).toEqual(expect.arrayContaining(["'self'", "pack:", "http://pack.localhost"]));
  });
  it("CSP lets a glTF fetch its data: buffers (M2), and nothing else changed scope", () => {
    expect(directive("connect-src")).toContain("data:");
    expect(directive("script-src")).toEqual(["'self'"]);
    expect(directive("default-src")).toEqual(["'self'"]);
  });
  it("the window gets core permissions and the updater's only (L1, WP-78 §19.27.7)", () => {
    const cap = JSON.parse(readFileSync(new URL("../../src-tauri/capabilities/default.json", import.meta.url), "utf8")) as { permissions: string[] };
    // The auto-updater (Iconarium's design) needs its plugin and a restart; nothing else is added.
    expect(cap.permissions).toEqual(["core:default", "updater:default", "process:allow-restart"]);
  });
});

describe("bridge base (L4)", () => {
  it("uses the page's loopback name so the grid's images are same-site", () => {
    expect(bridgeBase("http://127.0.0.1:1430", "localhost")).toBe("http://localhost:1430");
    expect(bridgeBase("http://localhost:1530", "127.0.0.1")).toBe("http://127.0.0.1:1530");
    expect(bridgeBase("http://127.0.0.1:1430", "127.0.0.1")).toBe("http://127.0.0.1:1430");
    expect(bridgeBase("http://127.0.0.1:1430", undefined)).toBe("http://127.0.0.1:1430");
    expect(bridgeBase("http://127.0.0.1:1430", "example.test")).toBe("http://127.0.0.1:1430");
  });
});

describe("thumbnails (L2)", () => {
  it("retries once under a distinct URL; data and blob URLs are not retried", () => {
    expect(retryUrl("http://thumb.localhost/ast_a/128?v=")).toBe("http://thumb.localhost/ast_a/128?v=&retry=1");
    expect(retryUrl("http://x/thumb/ast_a/128")).toBe("http://x/thumb/ast_a/128?retry=1");
    expect(retryUrl("data:image/png;base64,AA")).toBeNull();
    expect(retryUrl("blob:http://x/1")).toBeNull();
  });
  it("the asset in the detail panel is always in the visible lane", () => {
    expect(viewportLists(["a", "b"], ["c", "d"], "d")).toEqual({ visible: ["d", "a", "b"], nearby: ["c"] });
    expect(viewportLists(["a", "b"], ["c"], "b")).toEqual({ visible: ["a", "b"], nearby: ["c"] });
    expect(viewportLists(["a"], ["c"], null)).toEqual({ visible: ["a"], nearby: ["c"] });
  });
});

describe("three.js URL filter (L9)", () => {
  const base = "http://pack.localhost/";
  it("allows the pack base, blob: and data: only", () => {
    expect(allowedUrl("http://pack.localhost/dungeon/a%20b/x.bin", base)).toBe(true);
    expect(allowedUrl("data:application/octet-stream;base64,AAAA", base)).toBe(true);
    expect(allowedUrl("blob:http://tauri.localhost/1234", base)).toBe(true);
    expect(allowedUrl("https://evil.example/x.png", base)).toBe(false);
    expect(allowedUrl("http://pack.localhost.evil.example/x.png", base)).toBe(false);
    expect(allowedUrl("file:///C:/Windows/win.ini", base)).toBe(false);
    expect(allowedUrl("http://thumb.localhost/ast_x/512", base)).toBe(false);
    expect(allowedUrl(BLOCKED_URL, base)).toBe(false);
    expect(allowedUrl("http://localhost:1430/pack/p/x.bin", "http://localhost:1430/pack/")).toBe(true);
    expect(allowedUrl("http://localhost:1430/api/get_app_state", "http://localhost:1430/pack/")).toBe(false);
    // Without a pack base (mock), only blob: and data: pass.
    expect(allowedUrl("http://pack.localhost/p/x.bin", "")).toBe(false);
    expect(allowedUrl("http://x/y", "data:application/octet-stream;base64,")).toBe(false);
  });
  it("the manager rewrites refused URLs and reports them", () => {
    const failed: string[] = [];
    const m = guardedManager(base, failed);
    expect(m.resolveURL("http://pack.localhost/p/a.png")).toBe("http://pack.localhost/p/a.png");
    expect(m.resolveURL("https://evil.example/t.png")).toBe(BLOCKED_URL);
    m.itemError(BLOCKED_URL);
    m.itemError("http://pack.localhost/p/missing.png");
    expect(failed).toEqual(["https://evil.example/t.png", "http://pack.localhost/p/missing.png"]);
  });
});

describe("embedded glTF fixture (M2 self-test)", () => {
  it("carries the GLB's binary chunk as one data: buffer", () => {
    const glb = buildGlb({ clips: ["Sway"] });
    const gltf = JSON.parse(glbToEmbeddedGltf(glb)) as { buffers: { byteLength: number; uri: string }[]; bufferViews: { byteOffset: number; byteLength: number }[] };
    expect(gltf.buffers).toHaveLength(1);
    const [head, b64] = gltf.buffers[0].uri.split(",");
    expect(head).toBe("data:application/octet-stream;base64");
    const bytes = atob(b64).length;
    expect(bytes).toBe(gltf.buffers[0].byteLength);
    for (const v of gltf.bufferViews) expect(v.byteOffset + v.byteLength).toBeLessThanOrEqual(bytes);
  });
});
