import { describe, expect, it } from "vitest";
import { wavBytes } from "../fixtures/wav";
import { sniffAudio } from "./sniff";

describe("sniffAudio", () => {
  it("reads a WAV header", () => {
    const w = wavBytes(0.1, 22050);
    expect(sniffAudio(w.buffer.slice(w.byteOffset, w.byteOffset + w.byteLength) as ArrayBuffer)).toEqual({ rate: 22050, channels: 1 });
  });
  it("reads an Ogg Vorbis identification header", () => {
    const b = new Uint8Array(100);
    b.set([0x4f, 0x67, 0x67, 0x53], 0); // OggS
    b[26] = 1; // one segment
    b[27] = 30;
    b.set([1, 0x76, 0x6f, 0x72, 0x62, 0x69, 0x73], 28); // \x01vorbis
    b[39] = 2; // channels
    new DataView(b.buffer).setUint32(40, 44100, true);
    expect(sniffAudio(b.buffer)).toEqual({ rate: 44100, channels: 2 });
  });
  it("returns null for anything else and never throws on short input", () => {
    expect(sniffAudio(new ArrayBuffer(3))).toBeNull();
    expect(sniffAudio(new Uint8Array(200).fill(7).buffer)).toBeNull();
  });
});
