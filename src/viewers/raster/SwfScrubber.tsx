// The SWF frame scrubber of the raster viewer (WP-76U, contract v5 §19.26.5): a slider over the
// timeline's sampled frames, play/pause, ←/→ to step, space to play or pause, and the label
// `frame k / N`. Every frame is a PNG from the `thumb` protocol (`backend.frameUrl`, `?f=&v=`, 512 or
// 1024 px); SWF bytes never reach the web view. While playing, up to 4 frames ahead are fetched
// with at most 2 requests in flight; pausing or switching asset stops them. A frame that fails for a
// passing reason (503, or an image error) is asked again up to 3 times (0.5, 1, 2 s; FE-8 L7); a
// frame that fails for good keeps the previous image and marks its tick.
import { Pause, Play } from "lucide-react";
import { useCallback, useEffect, useReducer, useRef, useState, type KeyboardEvent } from "react";
import type { Timeline } from "../../api/types";
import { backend } from "../../app/backendRef";
import { ToolButton } from "../ui";
import { FrameQueue, frameLabel, frameSize, imageFrameLoad, nextIndex, playable, sampleDurationMs, sampleUrl, seekIndex, stepIndex, type FrameLoad } from "./scrubMath";

let loader: FrameLoad = imageFrameLoad;
/** Tests replace the image loader (jsdom decodes no images). Returns the previous one. */
export function setFrameLoader(l: FrameLoad): FrameLoad {
  const prev = loader;
  loader = l;
  return prev;
}

export interface Scrub {
  timeline: Timeline;
  /** Sample index the slider is on. */
  index: number;
  /** Frame size asked for (512 or 1024). */
  size: number;
  playing: boolean;
  /** URL of the image to show: the last frame that loaded (null until one has). */
  url: string | null;
  /** Sample index of `url`. */
  shown: number | null;
  /** Sample indices whose frame failed. */
  failed: ReadonlySet<number>;
  toggle(): void;
  step(delta: number): void;
  seek(index: number): void;
  onKeyDown(e: KeyboardEvent): void;
}

/** Scrubber state for a raster view with a timeline (null otherwise). */
export function useSwfScrubber(args: { id: string; version: string; timeline: Timeline | undefined; dpr: number; viewportWidth: number }): Scrub | null {
  const { id, version, timeline, dpr, viewportWidth } = args;
  const ok = playable(timeline);
  const n = ok ? timeline.sample.length : 0;
  const size = ok ? frameSize(dpr, viewportWidth, timeline.sizes) : 0;
  const [index, setIndex] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [shown, setShown] = useState<{ i: number; url: string } | null>(null);
  const [failed, setFailed] = useState<ReadonlySet<number>>(() => new Set());
  const [tick, bump] = useReducer((x: number) => x + 1, 0);
  const indexRef = useRef(index);
  indexRef.current = index;

  const urlOf = useCallback((i: number) => sampleUrl(backend().frameUrl, id, version, size, timeline!, i), [id, version, size, timeline]);

  // One queue per asset, version and size; a switch drops everything in flight. Created in an
  // effect (not a memo) so a StrictMode remount gets a live queue.
  const [queue, setQueue] = useState<FrameQueue | null>(null);
  useEffect(() => {
    if (!ok) {
      setQueue(null);
      return;
    }
    const q = new FrameQueue(urlOf, (url, signal) => loader(url, signal), n, (i, s) => {
      if (s === "ok" && i === indexRef.current) setShown({ i, url: urlOf(i) });
      if (s === "failed") setFailed((f) => new Set(f).add(i));
      bump();
    });
    setQueue(q);
    // A size change keeps the position and the picture until the new size's frame arrives; an
    // asset switch remounts the viewer (AssetViewer's key).
    setFailed(new Set());
    return () => q.dispose();
  }, [ok, urlOf, n]);

  // The shown frame: fetch it, or show it at once when it is already loaded.
  useEffect(() => {
    if (!queue) return;
    queue.show(index);
    if (queue.state(index) === "ok") setShown((s) => (s?.i === index ? s : { i: index, url: urlOf(index) }));
  }, [queue, index, urlOf]);

  // Playback: the next sample comes after this one's duration, once this one has loaded or failed
  // (a slow frame holds the picture instead of skipping). Prefetch runs only while playing.
  useEffect(() => {
    if (!queue) return;
    if (!playing) {
      queue.pause();
      return;
    }
    queue.prefetch(index);
    const st = queue.state(index);
    if (st !== "ok" && st !== "failed") return;
    const t = setTimeout(() => setIndex((i) => nextIndex(i, n)), sampleDurationMs(timeline!, index));
    return () => clearTimeout(t);
  }, [queue, playing, index, n, timeline, tick]);

  const toggle = useCallback(() => setPlaying((p) => !p), []);
  const step = useCallback(
    (delta: number) => {
      setPlaying(false);
      setIndex((i) => stepIndex(i, delta, n));
    },
    [n],
  );
  const seek = useCallback(
    (v: number) => {
      setPlaying(false);
      setIndex(seekIndex(v, n));
    },
    [n],
  );
  const onKeyDown = useCallback(
    (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.metaKey) return;
      if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
        e.preventDefault();
        e.stopPropagation();
        step(e.key === "ArrowLeft" ? -1 : 1);
      } else if (e.key === " " || e.key === "Spacebar") {
        e.preventDefault();
        e.stopPropagation();
        toggle();
      }
    },
    [step, toggle],
  );

  if (!ok || !queue) return null;
  return { timeline, index, size, playing, url: shown?.url ?? null, shown: shown?.i ?? null, failed, toggle, step, seek, onKeyDown };
}

/** The controls: play/pause, the slider with a tick per sample (failed ticks marked), the label. */
export function SwfScrubber({ scrub }: { scrub: Scrub }) {
  const { timeline: t, index, playing, failed } = scrub;
  const n = t.sample.length;
  return (
    <div
      className="flex items-center gap-1.5 rounded-[7px] bg-bg/80 px-1.5 py-1 backdrop-blur-sm"
      data-testid="swf-scrubber"
      data-playing={playing ? "1" : "0"}
      data-index={index}
      data-frame={t.sample[index]}
      data-frame-size={scrub.size}
      role="group"
      aria-label="SWF frames"
      onKeyDown={scrub.onKeyDown}
    >
      <ToolButton label={playing ? "Pause" : "Play"} onClick={scrub.toggle}>
        {playing ? <Pause size={13} /> : <Play size={13} />}
      </ToolButton>
      <div className="relative min-w-0 flex-1">
        <input
          type="range"
          min={0}
          max={n - 1}
          step={1}
          value={index}
          aria-label="Frame"
          aria-valuetext={frameLabel(t, index)}
          className="focus-ring block h-4 w-full cursor-pointer rounded-[4px] accent-[var(--accent)] outline-none"
          onChange={(e) => scrub.seek(Number(e.currentTarget.value))}
        />
        <div className="pointer-events-none absolute inset-x-[7px] -bottom-1 h-1" aria-hidden="true">
          {t.sample.map((f, i) => (
            <span
              key={f}
              data-tick={i}
              data-failed={failed.has(i) ? "1" : undefined}
              className={`absolute top-0 h-1 w-px ${failed.has(i) ? "bg-danger" : "bg-fg-subtle/50"}`}
              style={{ left: `${n > 1 ? (i / (n - 1)) * 100 : 0}%`, width: failed.has(i) ? 2 : undefined }}
              title={failed.has(i) ? `frame ${f} could not be rendered` : undefined}
            />
          ))}
        </div>
      </div>
      <span className="w-[92px] shrink-0 text-right text-[10.5px] text-fg-muted tabular-nums" data-testid="swf-frame-label">
        {frameLabel(t, index)}
      </span>
    </div>
  );
}
