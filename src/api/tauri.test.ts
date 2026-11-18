import { describe, expect, it } from "vitest";
import { protocolUrl, thumbPath, toArrayBuffer } from "./tauri";

describe("tauri backend helpers", () => {
  it("protocolUrl uses http://x.localhost on Windows and x://localhost elsewhere", () => {
    expect(protocolUrl("thumb", "ast_1/256?v=a", true)).toBe("http://thumb.localhost/ast_1/256?v=a");
    expect(protocolUrl("pack", "Dungeon%20Pack/models/a.glb", false)).toBe("pack://localhost/Dungeon%20Pack/models/a.glb");
  });

  it("thumbPath carries size and version", () => {
    expect(thumbPath({ id: "ast_ABC", thumbVersion: "v 1" }, 256)).toBe("ast_ABC/256?v=v%201");
  });

  it("thumbPath encodes the ID into one path segment (WP-66 D4)", () => {
    expect(thumbPath({ id: "../../api/get_app_state?x=1#", thumbVersion: "" }, 128)).toBe("..%2F..%2Fapi%2Fget_app_state%3Fx%3D1%23/128?v=");
    expect(thumbPath({ id: "ast_a-b_9", thumbVersion: "ff" }, 512)).toBe("ast_a-b_9/512?v=ff");
  });

  it("toArrayBuffer accepts ArrayBuffer, typed arrays (with offset) and number arrays", () => {
    const u8 = new Uint8Array([9, 1, 2, 3, 4]);
    expect(new Uint8Array(toArrayBuffer(u8.subarray(1)))).toEqual(new Uint8Array([1, 2, 3, 4]));
    expect(new Uint8Array(toArrayBuffer([5, 6]))).toEqual(new Uint8Array([5, 6]));
    const ab = new ArrayBuffer(2);
    expect(toArrayBuffer(ab)).toBe(ab);
    expect(() => toArrayBuffer("nope")).toThrow();
  });
});
