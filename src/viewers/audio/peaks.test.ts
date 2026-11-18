import { describe, expect, it } from "vitest";
import { computePeaks, formatTime } from "./peaks";

describe("waveform peaks", () => {
  it("takes the max absolute value per bin across channels", () => {
    const l = new Float32Array([0, 0.5, -0.25, 0]);
    const r = new Float32Array([0, 0, -0.75, 0.1]);
    expect(Array.from(computePeaks([l, r], 2))).toEqual([0.5, 0.75]);
  });
  it("handles empty input", () => {
    expect(computePeaks([], 4)).toHaveLength(4);
  });
  it("formats times", () => {
    expect(formatTime(75.25)).toBe("1:15.3");
    expect(formatTime(NaN)).toBe("0:00.0");
  });
});
