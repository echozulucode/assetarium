// WP-76U (contract v5 §19.26.5): the scrubber's arithmetic: per-sample durations, looping, step and
// seek over sample indices, the frame-size rule, the prefetch queue (≤ 4 ahead, ≤ 2 in flight,
// canceled on pause and on asset switch) and the frame URLs the backends build.
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend, MISSING_FRAME_URL } from "../../api/mock";
import { sampleFrames } from "../../api/mocklib/formats";
import { framePath } from "../../api/tauri";
import type { Timeline } from "../../api/types";
import {
  FrameLoadError,
  FrameQueue,
  frameLabel,
  MAX_RETRIES,
  frameSize,
  indexForFrame,
  MAX_IN_FLIGHT,
  nextIndex,
  PREFETCH_AHEAD,
  playable,
  prefetchPlan,
  safeRate,
  sampleDurationMs,
  retryDelayMs,
  sampleUrl,
  seekIndex,
  stepIndex,
  transientFailure,
  type FrameLoad,
} from "./scrubMath";

const TL: Timeline = { frames: 9, frameRate: 24, sample: [1, 2, 5, 9], sizes: [512, 1024] };

/** A loader whose requests stay open until the test settles them. */
function deferredLoader() {
  const open = new Map<string, { resolve(): void; reject(e?: unknown): void; signal: AbortSignal }>();
  const calls: string[] = [];
  const load: FrameLoad = (url, signal) =>
    new Promise<void>((resolve, reject) => {
      calls.push(url);
      open.set(url, { resolve, reject, signal });
      signal.addEventListener("abort", () => reject(new Error("aborted")));
    });
  const settle = async (url: string, ok = true, err?: unknown) => {
    const o = open.get(url)!;
    open.delete(url);
    if (ok) o.resolve();
    else o.reject(err);
    await Promise.resolve();
    await Promise.resolve();
  };
  return { load, open, calls, settle };
}

const urlOf = (i: number) => `f${i}`;

describe("scrubMath: durations and looping", () => {
  it("shows sample i for (next − cur) / rate s and the last one for 1 / rate s", () => {
    expect([0, 1, 2, 3].map((i) => sampleDurationMs(TL, i))).toEqual([1000 / 24, 3000 / 24, 4000 / 24, 1000 / 24]);
    // 300 frames sampled to 120 at 30 fps: every step spans 2 or 3 frames; the whole loop is ~N / rate
    const long = { frameRate: 30, sample: sampleFrames(300) };
    const total = long.sample.reduce((n, _, i) => n + sampleDurationMs(long, i), 0);
    expect(total).toBeCloseTo((300 / 30) * 1000, 6);
  });

  it("guards the rate like the backend (12 when absent, clamped to [1, 60])", () => {
    expect([safeRate(NaN), safeRate(0), safeRate(-3), safeRate(0.5), safeRate(240), safeRate(24)]).toEqual([12, 12, 12, 1, 60, 24]);
    expect(sampleDurationMs({ frameRate: 0, sample: [1, 2] }, 0)).toBeCloseTo(1000 / 12);
  });

  it("playback loops from the last sample to the first", () => {
    expect([nextIndex(0, 4), nextIndex(2, 4), nextIndex(3, 4)]).toEqual([1, 3, 0]);
    expect(nextIndex(5, 0)).toBe(0);
  });

  it("needs N ≥ 2 and two samples", () => {
    expect(playable(TL)).toBe(true);
    expect(playable({ ...TL, frames: 1, sample: [1] })).toBe(false);
    expect(playable(undefined)).toBe(false);
  });

  it("matches the contract's sampling (≤ 120, strictly increasing, first 1, last N)", () => {
    expect(sampleFrames(48)).toEqual(Array.from({ length: 48 }, (_, i) => i + 1));
    const s = sampleFrames(300);
    expect([s.length, s[0], s[60], s[119]]).toEqual([120, 1, 151, 300]);
    expect(s.every((f, i) => i === 0 || f > s[i - 1])).toBe(true);
  });
});

describe("scrubMath: step and seek map to sample indices", () => {
  it("←/→ step one sample, clamped to the ends", () => {
    expect([stepIndex(0, -1, 4), stepIndex(0, 1, 4), stepIndex(3, 1, 4), stepIndex(2, -1, 4)]).toEqual([0, 1, 3, 1]);
  });

  it("the slider seeks to a sample index (rounded, clamped)", () => {
    expect([seekIndex(1.6, 4), seekIndex(-2, 4), seekIndex(99, 4), seekIndex(NaN, 4)]).toEqual([2, 0, 3, 0]);
  });

  it("a frame number maps to the last sample at or before it", () => {
    expect([1, 2, 4, 5, 8, 9, 50, 0].map((f) => indexForFrame(TL.sample, f))).toEqual([0, 1, 1, 2, 2, 3, 3, 0]);
  });

  it("labels the shown sample's frame over N", () => {
    expect([frameLabel(TL, 0), frameLabel(TL, 2), frameLabel(TL, 3)]).toEqual(["frame 1 / 9", "frame 5 / 9", "frame 9 / 9"]);
  });
});

describe("scrubMath: frame size", () => {
  it("is 1024 when DPR ≥ 2 or the viewport is wider than 600 CSS px, else 512", () => {
    expect(frameSize(1, 316)).toBe(512);
    expect(frameSize(1, 600)).toBe(512);
    expect(frameSize(1, 601)).toBe(1024);
    expect(frameSize(2, 316)).toBe(1024);
    expect(frameSize(1.5, 0)).toBe(512);
  });

  it("stays within what the timeline offers", () => {
    expect(frameSize(2, 900, [512])).toBe(512);
    expect(frameSize(1, 100, [1024])).toBe(1024);
    expect(frameSize(1, 100, [])).toBe(512);
  });
});

describe("scrubMath: prefetch", () => {
  it("plans at most 4 ahead (looping) within the free slots, skipping known frames", () => {
    const none = () => undefined;
    expect(prefetchPlan(0, 10, none, 0)).toEqual([1, 2]);
    expect(prefetchPlan(0, 10, none, 1)).toEqual([1]);
    expect(prefetchPlan(0, 10, none, 2)).toEqual([]);
    expect(prefetchPlan(8, 10, (i) => (i === 9 ? "ok" : undefined), 0)).toEqual([0, 1]);
    expect(prefetchPlan(0, 10, (i) => (i <= 4 ? "ok" : undefined), 0)).toEqual([]); // 5 is more than 4 ahead
    expect(prefetchPlan(0, 3, none, 0)).toEqual([1, 2]);
    expect([PREFETCH_AHEAD, MAX_IN_FLIGHT]).toEqual([4, 2]);
  });

  it("keeps ≤ 2 requests in flight and never fetches more than 4 ahead", async () => {
    const d = deferredLoader();
    const q = new FrameQueue(urlOf, d.load, 10);
    q.show(0);
    q.prefetch(0);
    expect(q.flying()).toEqual([0, 1]);
    await d.settle("f0");
    q.prefetch(0);
    expect(q.flying()).toEqual([1, 2]);
    for (let round = 0; round < 6; round++) {
      for (const u of [...d.open.keys()]) await d.settle(u);
      q.prefetch(0);
      expect(q.inFlight).toBeLessThanOrEqual(MAX_IN_FLIGHT);
    }
    expect([...d.calls].sort()).toEqual(["f0", "f1", "f2", "f3", "f4"]);
    expect([1, 2, 3, 4].map((i) => q.state(i))).toEqual(["ok", "ok", "ok", "ok"]);
    expect(q.state(5)).toBeUndefined();
  });

  it("a shown frame takes a prefetch slot and aborts a stale shown request", async () => {
    const d = deferredLoader();
    const q = new FrameQueue(urlOf, d.load, 10);
    q.prefetch(0);
    expect(q.flying()).toEqual([1, 2]);
    q.show(7);
    expect(q.inFlight).toBe(2);
    expect(q.flying()).toContain(7);
    const seven = d.open.get("f7")!.signal;
    q.show(8);
    expect(q.flying()).toContain(8);
    expect(q.flying()).not.toContain(7);
    expect(seven.aborted).toBe(true);
    expect(q.inFlight).toBeLessThanOrEqual(MAX_IN_FLIGHT);
  });

  it("pausing stops prefetch requests but not the shown frame", async () => {
    const d = deferredLoader();
    const q = new FrameQueue(urlOf, d.load, 10);
    q.show(0);
    q.prefetch(0);
    const prefetchSignal = d.open.get("f1")!.signal;
    q.pause();
    expect(prefetchSignal.aborted).toBe(true);
    expect(q.flying()).toEqual([0]);
    expect(q.state(1)).toBeUndefined(); // asked again after play
  });

  it("an asset switch (dispose) aborts everything and ignores late answers", async () => {
    const d = deferredLoader();
    const changes: [number, string][] = [];
    const q = new FrameQueue(urlOf, d.load, 10, (i, s) => changes.push([i, s]));
    q.show(0);
    q.prefetch(0);
    const signals = [...d.open.values()].map((o) => o.signal);
    q.dispose();
    expect(signals.every((s) => s.aborted)).toBe(true);
    expect(q.inFlight).toBe(0);
    q.prefetch(0);
    q.show(3);
    expect(d.calls).toEqual(["f0", "f1"]);
    expect(changes).toEqual([]);
  });

  it("a frame that fails for good (404) is remembered and not asked again", async () => {
    const d = deferredLoader();
    const changes: [number, string][] = [];
    const q = new FrameQueue(urlOf, d.load, 4, (i, s) => changes.push([i, s]));
    q.show(2);
    await d.settle("f2", false, new FrameLoadError(404));
    expect(q.state(2)).toBe("failed");
    q.show(2);
    expect(d.calls).toEqual(["f2"]);
    expect(changes).toEqual([[2, "failed"]]);
  });
});

// FE-8 L7: a transient failure (503: dropped, superseded or the catalog reopening; or an `<img>`
// error, whose status is unknown) is retried after 0.5, 1 and 2 s, then the frame is failed.
describe("scrubMath: transient frame failures are retried (FE-8 L7)", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("classifies 503 and unknown failures as transient, other statuses as final", () => {
    expect(transientFailure(new FrameLoadError(503))).toBe(true);
    expect(transientFailure(new FrameLoadError())).toBe(true);
    expect(transientFailure(new Error("frame failed"))).toBe(true);
    expect(transientFailure(undefined)).toBe(true);
    expect(transientFailure(new FrameLoadError(404))).toBe(false);
    expect(transientFailure(new FrameLoadError(500))).toBe(false);
    expect([0, 1, 2].map(retryDelayMs)).toEqual([500, 1000, 2000]);
  });

  it("retries the shown frame with backoff, at most MAX_RETRIES times", async () => {
    vi.useFakeTimers();
    const d = deferredLoader();
    const changes: [number, string][] = [];
    const q = new FrameQueue(urlOf, d.load, 4, (i, s) => changes.push([i, s]));
    q.show(2);
    for (let k = 0; k < MAX_RETRIES; k++) {
      await d.settle("f2", false, k === 1 ? new FrameLoadError() : new FrameLoadError(503));
      expect(q.state(2)).toBe("loading");
      expect(q.inFlight).toBe(0);
      q.show(2); // asked again during the wait: no request
      vi.advanceTimersByTime(retryDelayMs(k) - 1);
      expect(d.calls.length).toBe(k + 1);
      vi.advanceTimersByTime(1);
      expect(d.calls.length).toBe(k + 2);
    }
    await d.settle("f2", false, new FrameLoadError(503));
    expect(q.state(2)).toBe("failed");
    expect(q.retriesOf(2)).toBe(MAX_RETRIES);
    vi.advanceTimersByTime(60_000);
    expect(d.calls).toEqual(["f2", "f2", "f2", "f2"]);
    expect(changes).toEqual([[2, "failed"]]);
  });

  it("a retry that loads shows the frame; a 404 is not retried", async () => {
    vi.useFakeTimers();
    const d = deferredLoader();
    const changes: [number, string][] = [];
    const q = new FrameQueue(urlOf, d.load, 4, (i, s) => changes.push([i, s]));
    q.show(1);
    await d.settle("f1", false, new FrameLoadError(503));
    vi.advanceTimersByTime(500);
    await d.settle("f1");
    expect(q.state(1)).toBe("ok");
    expect(q.retriesOf(1)).toBe(0);
    q.show(3);
    await d.settle("f3", false, new FrameLoadError(404));
    vi.advanceTimersByTime(10_000);
    expect(q.state(3)).toBe("failed");
    expect(d.calls).toEqual(["f1", "f1", "f3"]);
    expect(changes).toEqual([
      [1, "ok"],
      [3, "failed"],
    ]);
  });

  it("a prefetch frame is planned again after its wait; a frame no longer shown is not fetched", async () => {
    vi.useFakeTimers();
    const d = deferredLoader();
    const changes: [number, string][] = [];
    const q = new FrameQueue(urlOf, d.load, 10, (i, s) => changes.push([i, s]));
    q.show(5);
    await d.settle("f5", false, new FrameLoadError(503));
    q.show(6); // the user moved on before the retry
    await d.settle("f6");
    expect(q.prefetch(6)).toEqual([7, 8]);
    await d.settle("f7", false, new FrameLoadError(503));
    expect(q.state(7)).toBe("loading");
    expect(q.prefetch(6)).toEqual([9]); // 7 waits, 8 is in flight
    vi.advanceTimersByTime(500);
    expect(d.calls.filter((u) => u === "f5")).toEqual(["f5"]); // forgotten, not fetched
    expect(q.state(5)).toBeUndefined();
    expect(q.state(7)).toBeUndefined();
    expect(changes).toContainEqual([7, "loading"]);
    await d.settle("f8");
    expect(q.prefetch(6)).toEqual([7]);
  });

  it("dispose cancels the retries that wait", async () => {
    vi.useFakeTimers();
    const d = deferredLoader();
    const q = new FrameQueue(urlOf, d.load, 4);
    q.show(2);
    await d.settle("f2", false, new FrameLoadError(503));
    q.dispose();
    vi.advanceTimersByTime(10_000);
    expect(d.calls).toEqual(["f2"]);
  });
});

describe("frame URLs come from the backend", () => {
  it("sampleUrl asks frameUrl with the view's version as the card's thumbVersion", () => {
    const seen: unknown[] = [];
    const url = sampleUrl((card, size, frame) => (seen.push([card, size, frame]), `u${frame}`), "ast_X", "5be07d3a19c4", 1024, TL, 2);
    expect(url).toBe("u5");
    expect(seen).toEqual([[{ id: "ast_X", thumbVersion: "5be07d3a19c4" }, 1024, 5]]);
  });

  it("the thumb protocol path carries f and v (tauri and bridge)", () => {
    expect(framePath({ id: "ast_ABC", thumbVersion: "v 1" }, 512, 12)).toBe("ast_ABC/512?f=12&v=v%201");
    expect(framePath({ id: "a/b", thumbVersion: "ff" }, 1024, 1)).toBe("a%2Fb/1024?f=1&v=ff");
  });

  it("the mock serves frames of its timeline at 512 and 1024 only; anything else does not load", () => {
    const mock = createMockBackend({ count: 10, samples: true });
    const v = "rswf0-100";
    const ok = mock.frameUrl({ id: "x", thumbVersion: v }, 512, 12);
    expect(ok.startsWith("data:image/png") || ok.startsWith("blob:")).toBe(true);
    expect(ok).not.toBe(MISSING_FRAME_URL);
    expect(mock.frameUrl({ id: "x", thumbVersion: v }, 512, 13)).not.toBe(ok); // a different frame
    expect(mock.frameUrl({ id: "x", thumbVersion: v }, 768, 12)).toBe(MISSING_FRAME_URL); // no snapping
    expect(mock.frameUrl({ id: "x", thumbVersion: v }, 512, 49)).toBe(MISSING_FRAME_URL); // not in the sample
    expect(mock.frameUrl({ id: "x", thumbVersion: "rswf1-100" }, 512, 1)).toBe(MISSING_FRAME_URL); // N = 1: no timeline
    expect(mock.frameUrl({ id: "x", thumbVersion: "rswf2-100" }, 1024, 151)).toBe(MISSING_FRAME_URL); // the banner's failing frame
    expect(mock.frameUrl({ id: "x", thumbVersion: "rswf2-100" }, 1024, 152)).toBe(MISSING_FRAME_URL); // between samples
    expect(mock.frameUrl({ id: "x", thumbVersion: "rswf2-100" }, 1024, 154)).not.toBe(MISSING_FRAME_URL);
  });
});
