import { describe, expect, test } from "bun:test";
import { copPoints } from "./stats";

describe("copPoints", () => {
  test("breaks the line where buckets are missing", () => {
    const points = copPoints({
      device: "derived",
      param: "cop",
      step: 60,
      points: [
        [600, 3.1, 3, 3.2],
        [660, 3.3, 3.2, 3.4],
        [1200, 4, 4, 4],
      ],
    });
    expect(points.map((p) => [p.x / 1000, p.y])).toEqual([
      [600, 3.1],
      [660, 3.3],
      [720, Number.NaN],
      [1200, 4],
    ]);
  });
});
