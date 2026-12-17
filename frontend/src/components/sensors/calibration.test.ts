import { expect, test } from "bun:test";
import { calibrate, suggestedOffset } from "./calibration";

const series = (param: string, values: [number, number][]) => ({
  device: "sensor",
  param,
  step: 60,
  points: values.map(([t, v]) => [t, v, v, v] as [number, number, number, number]),
});

test("calibrates on the minutes both have", () => {
  const a = series("hp_feed", [
    [0, 31.0],
    [60, 31.2],
    [120, 31.4],
  ]);
  const b = series("hp_return", [
    [60, 31.0],
    [120, 31.2],
    [180, 31.4],
  ]);
  const c = calibrate(a, b)!;
  expect(c.minutes).toBe(2);
  expect(c.mean).toBeCloseTo(0.2);
  expect(c.spread).toBeCloseTo(0);
  // b reads 0.2 K low: with -0.05 already set, it needs 0.15
  expect(suggestedOffset(c, -0.05)).toBe(0.15);
  expect(calibrate(a, series("x", []))).toBeNull();
});
