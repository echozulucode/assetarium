// Procedurally drawn placeholder thumbnails (SVG data URIs): generic shapes only, never artwork
// from a real pack. Cached by `thumbVersion` ("m3-210"), so a 250k catalog needs < 200 images.
const cache = new Map<string, string>();

const hsl = (h: number, s: number, l: number) => `hsl(${h} ${s}% ${l}%)`;

function model(shape: number, h: number): string {
  const top = hsl(h, 42, 62);
  const left = hsl(h, 40, 44);
  const right = hsl(h, 38, 34);
  const dark = hsl(h, 36, 24);
  switch (shape % 7) {
    case 0: // box with plank lines
      return `<polygon points="50,18 82,34 50,50 18,34" fill="${top}"/><polygon points="18,34 50,50 50,84 18,68" fill="${left}"/><polygon points="82,34 50,50 50,84 82,68" fill="${right}"/><path d="M18 46L50 62M18 57L50 73M82 46L50 62M82 57L50 73" stroke="${dark}" stroke-width="1.5" opacity=".55"/>`;
    case 1: // barrel
      return `<ellipse cx="50" cy="24" rx="22" ry="8" fill="${top}"/><path d="M28 24C24 44 24 56 28 76A22 8 0 0 0 72 76C76 56 76 44 72 24A22 8 0 0 1 28 24Z" fill="${left}"/><path d="M27 40A23 8 0 0 0 73 40M27 60A23 8 0 0 0 73 60" stroke="${dark}" stroke-width="3" fill="none"/>`;
    case 2: // pine
      return `<rect x="46" y="70" width="8" height="14" fill="${hsl(28, 40, 30)}"/><polygon points="50,12 72,40 28,40" fill="${hsl(140, 38, 36)}"/><polygon points="50,28 78,58 22,58" fill="${hsl(140, 40, 30)}"/><polygon points="50,44 84,76 16,76" fill="${hsl(140, 42, 24)}"/>`;
    case 3: // rock
      return `<polygon points="20,70 28,42 46,28 68,34 82,56 78,74 50,80" fill="${left}"/><polygon points="28,42 46,28 68,34 52,50" fill="${top}"/><polygon points="52,50 68,34 82,56 78,74 50,80" fill="${right}"/>`;
    case 4: // arch
      return `<path d="M20 82V40A30 30 0 0 1 80 40V82H64V42A14 14 0 0 0 36 42V82Z" fill="${left}"/><path d="M20 82V40A30 30 0 0 1 50 10V28A14 14 0 0 0 36 42V82Z" fill="${top}" opacity=".55"/><rect x="14" y="80" width="72" height="8" rx="2" fill="${dark}"/>`;
    case 6: // figure
      return `<circle cx="50" cy="26" r="11" fill="${top}"/><path d="M33 84V54A17 17 0 0 1 67 54V84Z" fill="${left}"/><rect x="33" y="62" width="34" height="5" fill="${dark}" opacity=".5"/><rect x="33" y="80" width="14" height="6" rx="2" fill="${right}"/><rect x="53" y="80" width="14" height="6" rx="2" fill="${right}"/>`;
    default: // gem
      return `<polygon points="50,14 80,38 50,86 20,38" fill="${left}"/><polygon points="50,14 80,38 50,40 20,38" fill="${top}"/><polygon points="50,40 80,38 50,86" fill="${right}"/>`;
  }
}

function image(shape: number, h: number): string {
  const a = hsl(h, 45, 52);
  const b = hsl((h + 40) % 360, 40, 38);
  switch (shape % 6) {
    case 0: {
      // pixel tile: 8x8 blocks
      let s = "";
      for (let y = 0; y < 8; y++) for (let x = 0; x < 8; x++) s += `<rect x="${14 + x * 9}" y="${14 + y * 9}" width="9" height="9" fill="${(x * 3 + y * 5 + shape) % 4 === 0 ? b : a}"/>`;
      return s;
    }
    case 1: // coin icon
      return `<circle cx="50" cy="50" r="30" fill="${a}"/><circle cx="50" cy="50" r="22" fill="none" stroke="${b}" stroke-width="4"/><rect x="46" y="36" width="8" height="28" rx="2" fill="${b}"/>`;
    case 2: // heart
      return `<path d="M50 82C20 60 14 42 24 30 34 18 48 24 50 34 52 24 66 18 76 30 86 42 80 60 50 82Z" fill="${a}"/>`;
    case 3: // star
      return `<polygon points="50,14 61,40 88,42 67,60 74,86 50,72 26,86 33,60 12,42 39,40" fill="${a}" stroke="${b}" stroke-width="3" stroke-linejoin="round"/>`;
    case 4: // gear
      return `<circle cx="50" cy="50" r="24" fill="${a}"/><circle cx="50" cy="50" r="9" fill="${b}"/>` + [0, 45, 90, 135].map((r) => `<rect x="44" y="16" width="12" height="68" rx="3" fill="${a}" transform="rotate(${r} 50 50)"/>`).join("");
    default: // blocky sprite
      return `<rect x="34" y="14" width="32" height="26" fill="${a}"/><rect x="26" y="40" width="48" height="30" fill="${b}"/><rect x="30" y="70" width="14" height="18" fill="${a}"/><rect x="56" y="70" width="14" height="18" fill="${a}"/><rect x="42" y="22" width="6" height="6" fill="#111" opacity=".7"/><rect x="54" y="22" width="6" height="6" fill="#111" opacity=".7"/>`;
  }
}

function sheet(shape: number, h: number): string {
  let s = `<rect x="10" y="16" width="80" height="68" rx="3" fill="${hsl(h, 20, 18)}"/>`;
  for (let y = 0; y < 4; y++)
    for (let x = 0; x < 5; x++) {
      const on = (x * 7 + y * 3 + shape) % 5 !== 0;
      s += `<rect x="${13 + x * 15.4}" y="${19 + y * 15.4}" width="13" height="13" fill="${on ? hsl((h + x * 14 + y * 9) % 360, 42, 48 + ((x + y) % 3) * 6) : "none"}" stroke="${hsl(h, 20, 34)}" stroke-width=".8"/>`;
    }
  return s;
}

function audio(shape: number, h: number): string {
  let s = `<rect x="8" y="26" width="84" height="48" rx="6" fill="${hsl(h, 22, 20)}"/>`;
  const n = 26;
  for (let i = 0; i < n; i++) {
    const env = Math.sin((i / (n - 1)) * Math.PI);
    const amp = 4 + 18 * env * (0.45 + 0.55 * Math.abs(Math.sin(i * 1.7 + shape * 2.3)));
    s += `<rect x="${12 + i * 3}" y="${50 - amp}" width="2" height="${amp * 2}" rx="1" fill="${hsl(h, 55, 60)}"/>`;
  }
  return s;
}

/** A file with a folded corner and a format label (url, xml: formats without a preview). */
function doc(label: string, h: number): string {
  return `<path d="M28 12H60L74 26V88H28Z" fill="${hsl(h, 12, 30)}"/><path d="M60 12V26H74" fill="${hsl(h, 12, 44)}"/>` +
    [40, 48, 56].map((y) => `<rect x="36" y="${y}" width="${y === 56 ? 20 : 30}" height="3" rx="1.5" fill="${hsl(h, 10, 55)}"/>`).join("") +
    `<text x="51" y="80" text-anchor="middle" font-family="sans-serif" font-size="11" font-weight="700" fill="${hsl(h, 30, 75)}">${label}</text>`;
}

/** Data URI for a `thumbVersion` such as `m3-210` (media letter, shape, hue), or `oxml-210`. */
export function thumbDataUri(thumbVersion: string): string {
  let uri = cache.get(thumbVersion);
  if (uri) return uri;
  const o = /^o([a-z0-9]{1,8})-(\d+)$/.exec(thumbVersion);
  const m = /^([mia])(\d+)-(\d+)$/.exec(thumbVersion) ?? ["", "m", "0", "200"];
  const shape = Number(m[2]);
  const hue = Number(m[3]);
  const body = o ? doc(o[1].toUpperCase(), Number(o[2])) : m[1] === "m" ? model(shape, hue) : m[1] === "a" ? audio(shape, hue) : shape === 99 ? sheet(shape, hue) : image(shape, hue);
  uri = "data:image/svg+xml;utf8," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">${body}</svg>`);
  cache.set(thumbVersion, uri);
  return uri;
}

/** `thumbVersion` string for an asset (the mock encodes its drawing parameters here). Format
 *  samples rendered by `raster.ts` use `rasterVersion` instead (mock.ts). */
export function thumbVersionFor(a: { media: string; kind: string; shape: number; hue: number; formats?: string[] }): string {
  if (a.media === "other") return `o${(a.formats?.[0] ?? "file").replace(/[^a-z0-9]/g, "").slice(0, 8) || "file"}-${a.hue}`;
  const letter = a.media === "model" ? "m" : a.media === "audio" ? "a" : "i";
  return `${letter}${a.kind === "sheet" ? 99 : a.shape}-${a.hue}`;
}
