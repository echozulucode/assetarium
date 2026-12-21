// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { decodeRows } from "./backend";

/** Build an "ASR1" reply: magic, u32 count, i64 generation, u32 rows (little-endian). */
function encode(generation: number, rows: number[]): ArrayBuffer {
  const buf = new ArrayBuffer(16 + rows.length * 4);
  const dv = new DataView(buf);
  "ASR1".split("").forEach((c, i) => dv.setUint8(i, c.charCodeAt(0)));
  dv.setUint32(4, rows.length, true);
  dv.setBigInt64(8, BigInt(generation), true);
  rows.forEach((r, i) => dv.setUint32(16 + i * 4, r, true));
  return buf;
}

describe("decodeRows (synthetic bytes)", () => {
  it("decodes count, generation and rows in order", () => {
    const r = decodeRows(encode(42, [7, 0, 4_000_000_000, 3]));
    expect(r.generation).toBe(42);
    expect(Array.from(r.rows)).toEqual([7, 0, 4_000_000_000, 3]);
  });

  it("decodes an empty result", () => {
    const r = decodeRows(encode(1, []));
    expect(r.rows.length).toBe(0);
    expect(r.generation).toBe(1);
  });

  it("rejects a wrong magic", () => {
    const buf = encode(1, [1]);
    new DataView(buf).setUint8(0, 0x58);
    expect(() => decodeRows(buf)).toThrow();
  });
});

// The Rust search_binary_fixture test checks this same file against encode_rows.
const FIXTURE = new URL("./fixtures/search.bin", import.meta.url);

describe("decodeRows (fixtures/search.bin from WP-61)", () => {
  it("matches the header and has `count` rows", () => {
    const bytes = readFileSync(FIXTURE);
    const buf = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
    const dv = new DataView(buf);
    const count = dv.getUint32(4, true);
    const r = decodeRows(buf);
    expect(r.rows.length).toBe(count);
    expect(buf.byteLength).toBe(16 + count * 4);
    expect(r.generation).toBe(0x1_0000_0002);
    expect(Array.from(r.rows)).toEqual([42, 0, 0xffff_ffff]);
  });
});
