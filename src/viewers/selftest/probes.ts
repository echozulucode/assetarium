// In-page subset of the §3 S3 probe table: the probes a browser's `fetch` delivers unchanged (it would
// normalise `..` and `//` before sending, so those rows are covered by the Rust tests, not here).
export interface Probe {
  path: string;
  expected: number;
  layer: string;
}

export const PROBES: Probe[] = [
  { path: "%zz", expected: 400, layer: "decode" },
  { path: "%ff.png", expected: 400, layer: "decode" },
  { path: "..%2fsecret.png", expected: 403, layer: "RelPath" },
  { path: "a%2fb", expected: 403, layer: "RelPath (encoded slash)" },
  { path: "%5c..%5csecret.png", expected: 403, layer: "RelPath (backslash)" },
  { path: "%5c%5cserver%5cshare", expected: 403, layer: "RelPath (backslash)" },
  { path: "C:%5cWindows", expected: 403, layer: "RelPath (colon)" },
  { path: "x.bin%00.png", expected: 403, layer: "RelPath (nul)" },
  { path: "%00", expected: 403, layer: "RelPath (nul)" },
  { path: "x.bin%20", expected: 403, layer: "RelPath (trailing space)" },
  { path: "CON", expected: 403, layer: "RelPath (device name)" },
  { path: "%252e%252e/secret.png", expected: 404, layer: "canonicalize (decoded once)" },
];

/** Unknown pack: 404 from the lookup layer. */
export const UNKNOWN_PACK_PROBE: Probe = { path: "nope/x.bin", expected: 404, layer: "pack lookup" };

/** `<scheme+host>/<pack>/` of a real pack file URL, so probes hit the same handler and pack. */
export function probeBase(packUrl: string, packPath: string): string {
  const first = packPath.split("/")[0];
  return packUrl.slice(0, packUrl.length - packPath.length) + first + "/";
}

export function probeUrl(base: string, p: Probe): string {
  return p === UNKNOWN_PACK_PROBE ? base.slice(0, base.length - base.slice(0, -1).split("/").pop()!.length - 1) + p.path : base + p.path;
}
