/** A generated mono 16-bit WAV: two decaying notes with a gap, so the waveform has visible shape. */
export function wavBytes(seconds = 2, rate = 22050): Uint8Array {
  const n = Math.floor(seconds * rate);
  const out = new Uint8Array(44 + n * 2);
  const dv = new DataView(out.buffer);
  const str = (o: number, s: string) => [...s].forEach((ch, i) => dv.setUint8(o + i, ch.charCodeAt(0)));
  str(0, "RIFF");
  dv.setUint32(4, 36 + n * 2, true);
  str(8, "WAVEfmt ");
  dv.setUint32(16, 16, true);
  dv.setUint16(20, 1, true);
  dv.setUint16(22, 1, true);
  dv.setUint32(24, rate, true);
  dv.setUint32(28, rate * 2, true);
  dv.setUint16(32, 2, true);
  dv.setUint16(34, 16, true);
  str(36, "data");
  dv.setUint32(40, n * 2, true);
  for (let i = 0; i < n; i++) {
    const t = i / rate;
    const note = t < 0.8 ? { f: 440, t0: 0 } : t > 1.0 ? { f: 660, t0: 1.0 } : null;
    const v = note ? Math.sin(2 * Math.PI * note.f * t) * Math.exp(-(t - note.t0) * 3.2) * 0.8 : 0;
    dv.setInt16(44 + i * 2, Math.round(v * 32767), true);
  }
  return out;
}
