/** Reduce PCM channels to `bins` peak values in 0..1 (max abs across channels). */
export function computePeaks(channels: Float32Array[], bins: number): Float32Array {
  const out = new Float32Array(bins);
  if (!channels.length || !bins) return out;
  const n = channels[0].length;
  for (let b = 0; b < bins; b++) {
    const from = Math.floor((b * n) / bins);
    const to = Math.max(from + 1, Math.floor(((b + 1) * n) / bins));
    let m = 0;
    for (const ch of channels) for (let i = from; i < to && i < n; i++) m = Math.max(m, Math.abs(ch[i]));
    out[b] = Math.min(1, m);
  }
  return out;
}

export function formatTime(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "0:00.0";
  const m = Math.floor(sec / 60);
  const s = sec - m * 60;
  return `${m}:${s.toFixed(1).padStart(4, "0")}`;
}
