import { describe, expect, it } from "vitest";
import { PROBES, UNKNOWN_PACK_PROBE, probeBase, probeUrl } from "./probes";

describe("probe urls", () => {
  it("derives the pack base from a pack file URL", () => {
    const base = probeBase("http://pack.localhost/kay%20kit/a/b.glb", "kay%20kit/a/b.glb");
    expect(base).toBe("http://pack.localhost/kay%20kit/");
    expect(probeUrl(base, PROBES[2])).toBe("http://pack.localhost/kay%20kit/..%2fsecret.png");
    expect(probeUrl(base, UNKNOWN_PACK_PROBE)).toBe("http://pack.localhost/nope/x.bin");
  });
  it("every probe expects a refusal", () => {
    expect(PROBES.every((p) => p.expected >= 400)).toBe(true);
  });
});
