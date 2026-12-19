import { describe, expect, test } from "bun:test";
import { COP_AXIS_MAX, align, copAxisMax, copPoints } from "./stats";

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

describe("align", () => {
  const series = (param: string, step: number, points: [number, number][]) => ({
    device: "derived",
    param,
    step,
    points: points.map(([t, v]) => [t, v, v, v] as [number, number, number, number]),
  });

  test("a series is NaN before it was recorded and across its gaps", () => {
    const always = series(
      "a",
      60,
      [0, 60, 120, 180, 240].map((t) => [t, 1]),
    );
    const late = series("b", 60, [
      [120, 2],
      [240, 3],
    ]);
    const { times, values } = align([always, late]);
    expect(times).toEqual([0, 60, 120, 180, 240]);
    expect(values[0]).toEqual([1, 1, 1, 1, 1]);
    expect(values[1]).toEqual([Number.NaN, Number.NaN, 2, Number.NaN, 3]);
  });

  test("within its own bucket a series keeps its value", () => {
    const minutes = series("a", 60, [
      [0, 1],
      [60, 2],
    ]);
    const hourly = series("b", 3600, [[0, 5]]);
    expect(align([minutes, hourly]).values[1]).toEqual([5, 5]);
  });
});

describe("copAxisMax", () => {
  test("automatic up to the cap, the cap above it", () => {
    const series = (...ys: number[]) => [{ points: ys.map((y, x) => ({ x, y })) }];
    expect(copAxisMax(series(3.2, 4.8, Number.NaN))).toBeUndefined();
    expect(copAxisMax(series(3.2, COP_AXIS_MAX))).toBeUndefined();
    expect(copAxisMax(series(3.2, 23.9))).toBe(COP_AXIS_MAX);
    expect(copAxisMax([])).toBeUndefined();
  });
});
