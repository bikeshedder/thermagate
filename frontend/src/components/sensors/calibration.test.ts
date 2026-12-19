import { expect, test } from "bun:test";
import { calibrate, closestToMean, suggestedOffset } from "./calibration";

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

test("picks the sensor closest to the mean of all", () => {
  // the water cools: only the minutes all three have count
  const a = series("a", [
    [0, 20.0],
    [60, 19.9],
    [120, 30.0],
  ]);
  const b = series("b", [
    [0, 20.4],
    [60, 20.3],
  ]);
  const c = series("c", [
    [0, 20.1],
    [60, 20.0],
  ]);
  // means 19.95, 20.35, 20.05 – all 20.117
  expect(closestToMean([a, b, c])).toBe("c");
  expect(closestToMean([series("x", []), b])).toBe("b");
  expect(closestToMean([])).toBeUndefined();
});
