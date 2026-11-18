// Procedural fixtures for the mock backend and tests: a tiny PNG encoder (stored deflate blocks, so it
// is synchronous and dependency-free) and a generated sprite sheet. Nothing here is copied from a pack.

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = CRC_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function adler32(bytes: Uint8Array): number {
  let a = 1;
  let b = 0;
  for (let i = 0; i < bytes.length; i++) {
    a = (a + bytes[i]) % 65521;
    b = (b + a) % 65521;
  }
  return ((b << 16) | a) >>> 0;
}

function chunk(type: string, data: Uint8Array): Uint8Array {
  const out = new Uint8Array(12 + data.length);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, data.length);
  for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i);
  out.set(data, 8);
  dv.setUint32(8 + data.length, crc32(out.subarray(4, 8 + data.length)));
  return out;
}

/** Encode RGBA8 pixels (row-major, w*h*4 bytes) as a PNG. */
export function encodePng(w: number, h: number, rgba: Uint8Array): Uint8Array {
  const raw = new Uint8Array(h * (1 + w * 4));
  for (let y = 0; y < h; y++) raw.set(rgba.subarray(y * w * 4, (y + 1) * w * 4), y * (1 + w * 4) + 1);
  const blocks: Uint8Array[] = [new Uint8Array([0x78, 0x01])];
  for (let o = 0; o < raw.length; o += 65535) {
    const n = Math.min(65535, raw.length - o);
    const hdr = new Uint8Array([o + n >= raw.length ? 1 : 0, n & 255, n >> 8, ~n & 255, (~n >> 8) & 255]);
    blocks.push(hdr, raw.subarray(o, o + n));
  }
  const ad = new Uint8Array(4);
  new DataView(ad.buffer).setUint32(0, adler32(raw));
  blocks.push(ad);
  const idat = concat(blocks);
  const ihdr = new Uint8Array(13);
  const dv = new DataView(ihdr.buffer);
  dv.setUint32(0, w);
  dv.setUint32(4, h);
  ihdr.set([8, 6, 0, 0, 0], 8);
  return concat([new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", idat), chunk("IEND", new Uint8Array(0))]);
}

export function concat(parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}

function hsl(h: number, s: number, l: number): [number, number, number] {
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    return Math.round(255 * (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))));
  };
  return [f(0), f(8), f(4)];
}

export const SHEET_TILE = 16;
export const SHEET_COLS = 8;
export const SHEET_ROWS = 6;

/**
 * A 128x96 sheet of 16-px cells (8 columns x 6 rows). Each row is a small character in its own
 * hue; each column moves the legs and bobs the body, so playing a row reads as a walk cycle.
 * Row 5 is left empty from column 5 on, to exercise empty-cell handling.
 */
export function sheetPng(): { png: Uint8Array; width: number; height: number } {
  const W = SHEET_COLS * SHEET_TILE;
  const H = SHEET_ROWS * SHEET_TILE;
  const px = new Uint8Array(W * H * 4);
  const put = (x: number, y: number, c: [number, number, number]) => {
    if (x < 0 || y < 0 || x >= W || y >= H) return;
    const i = (y * W + x) * 4;
    px[i] = c[0];
    px[i + 1] = c[1];
    px[i + 2] = c[2];
    px[i + 3] = 255;
  };
  for (let r = 0; r < SHEET_ROWS; r++) {
    for (let c = 0; c < SHEET_COLS; c++) {
      if (r === SHEET_ROWS - 1 && c >= 5) continue;
      const ox = c * SHEET_TILE;
      const oy = r * SHEET_TILE;
      const body = hsl((r * 55 + 200) % 360, 0.65, 0.55);
      const dark = hsl((r * 55 + 200) % 360, 0.65, 0.3);
      const skin: [number, number, number] = [244, 208, 170];
      const bob = c % 2;
      for (let y = 0; y < 7; y++) for (let x = 0; x < 6; x++) put(ox + 5 + x, oy + 6 + y - bob, body);
      for (let y = 0; y < 5; y++) for (let x = 0; x < 6; x++) put(ox + 5 + x, oy + 1 + y - bob, skin);
      put(ox + 6, oy + 3 - bob, [20, 20, 30]);
      put(ox + 9, oy + 3 - bob, [20, 20, 30]);
      const swing = Math.round(Math.sin((c / SHEET_COLS) * Math.PI * 2) * 3);
      for (let y = 0; y < 3; y++) {
        put(ox + 6 - swing, oy + 13 + y, dark);
        put(ox + 9 + swing, oy + 13 + y, dark);
      }
      // cell corner marks make the grid easy to see
      put(ox, oy, [255, 255, 255]);
    }
  }
  return { png: encodePng(W, H, px), width: W, height: H };
}

/** A 64x64 icon-like image with a transparent corner, for the plain image viewer. */
export function imagePng(): { png: Uint8Array; width: number; height: number } {
  const S = 32;
  const px = new Uint8Array(S * S * 4);
  for (let y = 0; y < S; y++)
    for (let x = 0; x < S; x++) {
      const i = (y * S + x) * 4;
      const d = Math.hypot(x - 15.5, y - 15.5);
      if (d > 14.5) continue;
      const ring = d > 11 ? 1 : 0;
      const [r, g, b] = ring ? hsl(30, 0.8, 0.5) : hsl(210 + x * 3, 0.6, 0.35 + y / 120);
      px[i] = r;
      px[i + 1] = g;
      px[i + 2] = b;
      px[i + 3] = 255;
    }
  return { png: encodePng(S, S, px), width: S, height: S };
}
