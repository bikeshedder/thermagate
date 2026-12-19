import { describe, expect, test } from "bun:test";
import { COP_AXIS_MAX, align, copAxisMax } from "./stats";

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
    expect(copAxisMax([3.2, 4.8, Number.NaN])).toBeUndefined();
    expect(copAxisMax([3.2, COP_AXIS_MAX])).toBeUndefined();
    expect(copAxisMax([3.2, 23.9])).toBe(COP_AXIS_MAX);
    expect(copAxisMax([])).toBeUndefined();
  });
});
