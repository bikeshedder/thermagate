import { describe, expect, test } from "bun:test";
import { modeSpans } from "./spans";

describe("modeSpans", () => {
  test("a request with the compressor off is its own span", () => {
    const spans = modeSpans(
      [
        [0, "HotWater"],
        [400, "NoRequest"],
        [500, undefined],
      ],
      [
        [0, true],
        [100, false],
        [300, true],
        [450, false],
      ],
      600,
    );
    expect(spans.map((s) => [s.from, s.to, s.code, s.off])).toEqual([
      [0, 100, "HotWater", false],
      [100, 300, "HotWater", true],
      [300, 400, "HotWater", false],
      // no request: never off, one span across the compressor's stop
      [400, 500, "NoRequest", false],
      [500, 600, undefined, false],
    ]);
  });
});
