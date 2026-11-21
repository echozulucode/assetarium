// Pure arithmetic of the SWF frame scrubber (WP-76U, contract v5 §19.26.5): how long each sampled
// frame is shown, looping, stepping and seeking over sample indices, which frame size to ask the
// `thumb` protocol for, and the prefetch queue (≤ 4 frames ahead, ≤ 2 requests in flight). The
// scrubber only ever loads `thumb` frame URLs; SWF bytes never reach the web view.
import type { Timeline } from "../../api/types";

/** Frames are fetched this far ahead of the shown one while playing. */
export const PREFETCH_AHEAD = 4;
/** At most this many frame requests (shown frame and prefetch together) are in flight. */
export const MAX_IN_FLIGHT = 2;
/** The two frame sizes the protocol serves (`asset_render::FRAME_SIZES`). */
export const FRAME_SIZES = [512, 1024] as const;
/** A frame that fails for a passing reason is asked again at most this many times (FE-8 L7). */
export const MAX_RETRIES = 3;
/** The first retry waits this long; each further one twice as long (0.5, 1, 2 s). */
export const RETRY_BASE_MS = 500;

/** Why a frame did not load. `status` is the HTTP status when the loader knows it; an `<img>`
 *  error does not tell it. */
export class FrameLoadError extends Error {
  constructor(readonly status?: number) {
    super(status === undefined ? "frame failed" : `frame failed (${status})`);
  }
}

/** A failure worth another try (FE-8 L7): 503 (the pool dropped or superseded the request, or the
 *  catalog was reopening; the server sends `Retry-After`), or a failure whose status is unknown (an
 *  `<img>` error never says). Any other status (404: not a frame of this asset) is final. */
export function transientFailure(e: unknown): boolean {
  const status = e instanceof FrameLoadError ? e.status : (e as { status?: unknown } | null)?.status;
  if (typeof status !== "number") return true;
  return status === 503;
}

/** The wait before retry `k` (0-based). */
export function retryDelayMs(k: number): number {
  return RETRY_BASE_MS * 2 ** Math.max(0, k);
}

/** The backend already clamps the rate to [1, 60] (12 when absent); the UI guards it again. */
export function safeRate(rate: number): number {
  if (!Number.isFinite(rate) || rate <= 0) return 12;
  return Math.min(60, Math.max(1, rate));
}

/** Whether a raster view carries a playable timeline (an SWF with N ≥ 2 and ≥ 2 samples). */
export function playable(t: Timeline | undefined | null): t is Timeline {
  return !!t && t.frames >= 2 && Array.isArray(t.sample) && t.sample.length >= 2;
}

/** How long sample `i` is shown, in ms: `(sample[i+1] − sample[i]) / frameRate` s, and
 *  `1 / frameRate` s for the last one. */
export function sampleDurationMs(t: Pick<Timeline, "sample" | "frameRate">, i: number): number {
  const rate = safeRate(t.frameRate);
  const s = t.sample;
  const span = i >= 0 && i < s.length - 1 ? Math.max(1, s[i + 1] - s[i]) : 1;
  return (span / rate) * 1000;
}

/** The sample index after `i` during playback; playback loops. */
export function nextIndex(i: number, n: number): number {
  if (n <= 0) return 0;
  return (i + 1) % n;
}

/** ←/→: one sample index back or forward, kept within [0, n − 1]. */
export function stepIndex(i: number, delta: number, n: number): number {
  if (n <= 0) return 0;
  return Math.min(n - 1, Math.max(0, Math.round(i) + Math.round(delta)));
}

/** The sample index that shows frame `frame`: the last sample at or before it (a frame between
 *  two samples shows the earlier one), clamped to the first and last sample. */
export function indexForFrame(sample: readonly number[], frame: number): number {
  if (sample.length === 0) return 0;
  let lo = 0;
  let hi = sample.length - 1;
  if (frame <= sample[0]) return 0;
  if (frame >= sample[hi]) return hi;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (sample[mid] <= frame) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** The slider position (a sample index) for a raw slider value. */
export function seekIndex(value: number, n: number): number {
  if (n <= 0 || !Number.isFinite(value)) return 0;
  return Math.min(n - 1, Math.max(0, Math.round(value)));
}

/** Frame size: 1024 when DPR ≥ 2 or the viewport is wider than 600 CSS px, else 512; from what the
 *  timeline offers (`sizes`, normally [512, 1024]), the wanted size if offered, else the nearest. */
export function frameSize(dpr: number, viewportWidth: number, offered: readonly number[] = FRAME_SIZES): number {
  const want = dpr >= 2 || viewportWidth > 600 ? 1024 : 512;
  const sizes = [...new Set(offered.filter((s) => Number.isFinite(s) && s > 0))].sort((a, b) => a - b);
  if (sizes.length === 0 || sizes.includes(want)) return want;
  return sizes.reduce((best, s) => (Math.abs(s - want) < Math.abs(best - want) ? s : best), sizes[0]);
}

/** "frame 12 / 48": the shown sample's frame number over N. */
export function frameLabel(t: Pick<Timeline, "frames" | "sample">, i: number): string {
  const k = t.sample[Math.min(t.sample.length - 1, Math.max(0, i))] ?? 1;
  return `frame ${k} / ${t.frames}`;
}

/** The URL of sample `i` at `size`, through the backend's `frameUrl` (`thumb` protocol,
 *  `?f=&v=`). `version` is the raster view's version. */
export type FrameUrlFn = (card: { id: string; thumbVersion: string }, size: number, frame: number) => string;
export function sampleUrl(frameUrl: FrameUrlFn, id: string, version: string, size: number, t: Pick<Timeline, "sample">, i: number): string {
  return frameUrl({ id, thumbVersion: version }, size, t.sample[i]);
}

/** The sample indices to fetch ahead of `cur` (looping), at most `PREFETCH_AHEAD`, skipping those
 *  already loaded, failed or in flight, and no more than the free request slots. */
export function prefetchPlan(cur: number, n: number, state: (i: number) => FrameState | undefined, inFlight: number): number[] {
  const out: number[] = [];
  let free = MAX_IN_FLIGHT - inFlight;
  for (let k = 1; k <= Math.min(PREFETCH_AHEAD, n - 1) && free > 0; k++) {
    const i = (cur + k) % n;
    if (state(i) !== undefined) continue;
    out.push(i);
    free--;
  }
  return out;
}

export type FrameState = "loading" | "ok" | "failed";

/** Loads one frame image; rejects when it fails. Must stop when `signal` aborts. */
export type FrameLoad = (url: string, signal: AbortSignal) => Promise<void>;

/**
 * The frames of one asset at one size: which are loaded, failed or in flight. `show(i)` asks for
 * the shown frame (it is never refused, and a shown request that is no longer wanted is aborted);
 * `prefetch(cur)` fills the remaining slots with frames ahead. `pause()` aborts prefetch requests;
 * `dispose()` (asset or size switch) aborts everything and ignores late answers. A frame that fails
 * for a passing reason ([`transientFailure`]) is asked again after `retryDelayMs`, at most
 * `MAX_RETRIES` times, and stays `loading` meanwhile; then, or at once for a final failure (404),
 * it is `failed` for as long as the queue lives.
 */
export class FrameQueue {
  private readonly states = new Map<number, FrameState>();
  private readonly flights = new Map<number, { ctl: AbortController; kind: "show" | "prefetch" }>();
  private readonly retries = new Map<number, number>();
  private readonly timers = new Map<number, ReturnType<typeof setTimeout>>();
  /** The index last passed to `show`. */
  private shown: number | null = null;
  private disposed = false;

  constructor(
    private readonly url: (i: number) => string,
    private readonly load: FrameLoad,
    private readonly n: number,
    private readonly onChange: (i: number, s: FrameState) => void = () => {},
  ) {}

  state(i: number): FrameState | undefined {
    return this.states.get(i);
  }

  get inFlight(): number {
    return this.flights.size;
  }

  /** Indices currently being fetched (tests, diagnostics). */
  flying(): number[] {
    return [...this.flights.keys()].sort((a, b) => a - b);
  }

  /** The shown frame: fetched now unless loaded, failed or already in flight. Shown requests for
   *  other frames are aborted, so seeking quickly never piles up requests. */
  show(i: number): void {
    if (this.disposed) return;
    this.shown = i;
    for (const [j, f] of this.flights) if (j !== i && f.kind === "show") this.abort(j);
    const f = this.flights.get(i);
    if (f) {
      f.kind = "show";
      return;
    }
    if (this.states.has(i)) return;
    // Make room: the shown frame never waits behind prefetches.
    while (this.flights.size >= MAX_IN_FLIGHT) {
      const victim = [...this.flights].find(([, x]) => x.kind === "prefetch");
      if (!victim) break;
      this.abort(victim[0]);
    }
    this.start(i, "show");
  }

  /** Fetch up to `PREFETCH_AHEAD` frames after `cur` within the free slots. */
  prefetch(cur: number): number[] {
    if (this.disposed) return [];
    const plan = prefetchPlan(cur, this.n, (i) => this.states.get(i), this.flights.size);
    for (const i of plan) this.start(i, "prefetch");
    return plan;
  }

  /** Paused: prefetch requests stop; a shown request continues. */
  pause(): void {
    for (const [i, f] of [...this.flights]) if (f.kind === "prefetch") this.abort(i);
  }

  /** Asset or size switch: everything stops and late answers are ignored. */
  dispose(): void {
    this.disposed = true;
    for (const i of [...this.flights.keys()]) this.abort(i);
    for (const t of this.timers.values()) clearTimeout(t);
    this.timers.clear();
  }

  /** Retries already spent on sample `i` (tests, diagnostics). */
  retriesOf(i: number): number {
    return this.retries.get(i) ?? 0;
  }

  private abort(i: number): void {
    const f = this.flights.get(i);
    if (!f) return;
    this.flights.delete(i);
    this.states.delete(i);
    f.ctl.abort();
  }

  private start(i: number, kind: "show" | "prefetch"): void {
    const ctl = new AbortController();
    this.flights.set(i, { ctl, kind });
    this.states.set(i, "loading");
    let url: string;
    try {
      url = this.url(i);
    } catch {
      this.settle(i, ctl, "failed");
      return;
    }
    this.load(url, ctl.signal).then(
      () => this.settle(i, ctl, "ok"),
      (e: unknown) => this.settle(i, ctl, "failed", e),
    );
  }

  private settle(i: number, ctl: AbortController, s: FrameState, err?: unknown): void {
    if (this.disposed || ctl.signal.aborted || this.flights.get(i)?.ctl !== ctl) return;
    this.flights.delete(i);
    const spent = this.retries.get(i) ?? 0;
    if (s === "failed" && spent < MAX_RETRIES && transientFailure(err)) {
      // Held as `loading` (no request) until the retry: neither `show` nor `prefetch` asks again
      // meanwhile, and playback keeps the previous picture.
      this.retries.set(i, spent + 1);
      this.states.set(i, "loading");
      this.timers.set(
        i,
        setTimeout(() => this.retry(i), retryDelayMs(spent)),
      );
      return;
    }
    if (s === "ok") this.retries.delete(i);
    this.states.set(i, s);
    this.onChange(i, s);
  }

  /** The wait is over: the shown frame is asked again now; another one is forgotten, so the next
   *  prefetch plans it (`onChange` with `loading` wakes the owner). */
  private retry(i: number): void {
    this.timers.delete(i);
    if (this.disposed || this.flights.has(i)) return;
    this.states.delete(i);
    if (this.shown === i) this.show(i);
    else this.onChange(i, "loading");
  }
}

/** Browser frame loader: an `Image` decode of the `thumb` URL; aborting clears its `src`. */
export const imageFrameLoad: FrameLoad = (url, signal) =>
  new Promise<void>((resolve, reject) => {
    if (signal.aborted) {
      reject(new DOMException("aborted", "AbortError"));
      return;
    }
    const im = new Image();
    const stop = () => {
      im.onload = im.onerror = null;
      im.src = "";
      reject(new DOMException("aborted", "AbortError"));
    };
    signal.addEventListener("abort", stop, { once: true });
    im.onload = () => {
      signal.removeEventListener("abort", stop);
      resolve();
    };
    im.onerror = () => {
      signal.removeEventListener("abort", stop);
      // An `<img>` does not tell the status (and the web view's CSP keeps `fetch` off the
      // `thumb` protocol), so the failure is retried as a possibly passing one (FE-8 L7).
      reject(new FrameLoadError());
    };
    im.decoding = "async";
    im.src = url;
  });
