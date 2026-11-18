/** Sample rate and channel count read from a file's own header (WAV, Ogg Vorbis/Opus); null otherwise.
 *  `decodeAudioData` resamples to the context rate, so the decoded buffer cannot tell us this. */
export function sniffAudio(buf: ArrayBuffer): { rate: number; channels: number } | null {
  const b = new Uint8Array(buf, 0, Math.min(buf.byteLength, 4096));
  const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  const tag = (o: number, s: string) => [...s].every((c, i) => b[o + i] === c.charCodeAt(0));
  if (b.length >= 28 && tag(0, "RIFF") && tag(8, "WAVE")) {
    for (let o = 12; o + 8 <= b.length; ) {
      const size = dv.getUint32(o + 4, true);
      if (tag(o, "fmt ") && o + 16 <= b.length) return { channels: dv.getUint16(o + 10, true), rate: dv.getUint32(o + 12, true) };
      o += 8 + size + (size & 1);
    }
    return null;
  }
  if (b.length >= 64 && tag(0, "OggS")) {
    for (let o = 27; o + 16 < Math.min(b.length, 120); o++) {
      if (b[o] === 1 && tag(o + 1, "vorbis")) return { channels: b[o + 11], rate: dv.getUint32(o + 12, true) };
      if (tag(o, "OpusHead")) return { channels: b[o + 9], rate: dv.getUint32(o + 12, true) };
    }
  }
  return null;
}
