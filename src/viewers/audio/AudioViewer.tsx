import { Pause, Play, Repeat } from "lucide-react";
import { useEffect, useRef, useState, type PointerEvent as RPointerEvent } from "react";
import type { AssetView } from "../../api/types";
import { backend } from "../../app/backendRef";
import { useElementSize } from "../../hooks/useElementSize";
import { cardCache } from "../../stores/cardCache";
import { Notice, ToolButton } from "../ui";
import { viewerUrl } from "../urls";
import { computePeaks, formatTime } from "./peaks";
import { sniffAudio } from "./sniff";

/** Largest file we decode in the page to draw a waveform; bigger files use the backend's thumbnail. */
const MAX_DECODE_BYTES = 24 * 1024 * 1024;

export function AudioViewer({ view }: { view: AssetView }) {
  const v = view.viewer;
  const url = v.main ? viewerUrl(v.main, "audio") : null;
  const audioRef = useRef<HTMLAudioElement>(null);
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const size = useElementSize(hostRef);
  const [peaks, setPeaks] = useState<Float32Array | null>(null);
  const [meta, setMeta] = useState<{ rate: number; channels: number; duration: number } | null>(null);
  const [playing, setPlaying] = useState(false);
  const [loop, setLoop] = useState(false);
  const [t, setT] = useState(0);
  const [duration, setDuration] = useState((v.durationMs ?? 0) / 1000);
  const [problem, setProblem] = useState<string | null>(v.problem);
  const scrubbing = useRef(false);

  const card = cardCache.byId(view.detail.id);
  const thumb = card ? backend().thumbnailUrl(card, 512) : null;

  useEffect(() => {
    if (!url) return;
    const ctl = new AbortController();
    let ctx: AudioContext | null = null;
    (async () => {
      try {
        const r = await fetch(url, { signal: ctl.signal });
        if (!r.ok) throw new Error(`${r.status}`);
        const len = Number(r.headers.get("content-length") ?? 0);
        if (len > MAX_DECODE_BYTES) return;
        const buf = await r.arrayBuffer();
        if (buf.byteLength > MAX_DECODE_BYTES) return;
        ctx = new AudioContext();
        const dec = await ctx.decodeAudioData(buf.slice(0));
        const chans = Array.from({ length: dec.numberOfChannels }, (_, i) => dec.getChannelData(i));
        setPeaks(computePeaks(chans, 256));
        const head = sniffAudio(buf);
        setMeta({ rate: head?.rate ?? dec.sampleRate, channels: head?.channels ?? dec.numberOfChannels, duration: dec.duration });
        setDuration((d) => d || dec.duration);
      } catch {
        /* no waveform: the thumbnail (if any) and the player still work */
      } finally {
        void ctx?.close();
      }
    })();
    return () => ctl.abort();
  }, [url]);

  useEffect(() => {
    const c = canvasRef.current;
    if (!c || !size.width) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    c.width = Math.round(size.width * dpr);
    c.height = Math.round(size.height * dpr);
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, size.width, size.height);
    const mid = size.height / 2;
    const frac = duration > 0 ? t / duration : 0;
    if (peaks) {
      const bw = size.width / peaks.length;
      for (let i = 0; i < peaks.length; i++) {
        const h = Math.max(1, peaks[i] * (size.height - 16));
        g.fillStyle = (i + 0.5) / peaks.length <= frac ? "#7aa2ff" : "#4a5160";
        g.fillRect(i * bw, mid - h / 2, Math.max(1, bw - 1), h);
      }
    } else {
      g.fillStyle = "#4a5160";
      g.fillRect(0, mid - 0.5, size.width, 1);
    }
    g.fillStyle = "#f0b24a";
    g.fillRect(Math.round(frac * size.width), 0, 1, size.height);
  }, [peaks, size.width, size.height, t, duration]);

  const seekTo = (e: RPointerEvent) => {
    const a = audioRef.current;
    const r = canvasRef.current!.getBoundingClientRect();
    if (!a || !duration) return;
    const f = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    a.currentTime = f * duration;
    setT(a.currentTime);
  };

  const toggle = () => {
    const a = audioRef.current;
    if (!a) return;
    if (a.paused) a.play().catch((e) => setProblem(`Playback failed: ${e instanceof Error ? e.message : String(e)}`));
    else a.pause();
  };

  return (
    <div className="absolute inset-0 flex flex-col p-3" data-viewer="audio" data-playing={playing ? "1" : "0"} data-time={t.toFixed(3)}>
      <audio ref={audioRef} src={url ?? undefined} preload="metadata" loop={loop} onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)} onTimeUpdate={(e) => !scrubbing.current && setT(e.currentTarget.currentTime)} onLoadedMetadata={(e) => Number.isFinite(e.currentTarget.duration) && setDuration(e.currentTarget.duration)} onError={() => setProblem("This audio could not be played.")} />
      <div ref={hostRef} className="relative min-h-0 flex-1 overflow-hidden rounded-[8px] border border-line bg-bg/60">
        {!peaks && thumb && <img src={thumb} alt="" draggable={false} className="pointer-events-none absolute inset-0 h-full w-full object-fill opacity-80" />}
        <canvas ref={canvasRef} className="absolute inset-0 h-full w-full cursor-pointer touch-none" style={{ width: size.width, height: size.height }} aria-label="Waveform. Click or drag to seek." onPointerDown={(e) => { scrubbing.current = true; e.currentTarget.setPointerCapture(e.pointerId); seekTo(e); }} onPointerMove={(e) => scrubbing.current && seekTo(e)} onPointerUp={() => { scrubbing.current = false; }} />
      </div>
      <div className="mt-2 flex items-center gap-2">
        <ToolButton label={playing ? "Pause" : "Play"} onClick={toggle}>{playing ? <Pause size={14} /> : <Play size={14} />}</ToolButton>
        <ToolButton label="Loop" active={loop} onClick={() => setLoop(!loop)}><Repeat size={13} /></ToolButton>
        <span className="text-[12px] text-fg tabular-nums" data-testid="audio-time">{formatTime(t)} / {formatTime(duration)}</span>
        <span className="ml-auto truncate text-[11px] text-fg-subtle" data-testid="audio-meta">{meta ? `${(meta.rate / 1000).toFixed(meta.rate % 1000 ? 2 : 0)} kHz · ${meta.channels === 1 ? "mono" : meta.channels === 2 ? "stereo" : `${meta.channels} ch`}` : ""}</span>
      </div>
      {problem && <div className="mt-1.5"><Notice>{problem}</Notice></div>}
    </div>
  );
}
