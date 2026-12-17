import type { Series } from "../dashboard/stats";

/** Two sensors on the same pipe: how far apart they read */
export type Calibration = {
  /** Mean of a − b, K */
  mean: number;
  /** Standard deviation of a − b, K */
  spread: number;
  /** Minutes both had a value */
  minutes: number;
};

/** The difference of two sensors' 1-minute buckets where both have one; null without any */
export function calibrate(a: Series, b: Series): Calibration | null {
  const other = new Map(b.points.map((p) => [p[0], p[1]]));
  const diffs = a.points.flatMap((p) => {
    const value = other.get(p[0]);
    return value === undefined ? [] : [p[1] - value];
  });
  if (!diffs.length) return null;
  const mean = diffs.reduce((sum, d) => sum + d, 0) / diffs.length;
  const spread = Math.sqrt(diffs.reduce((sum, d) => sum + (d - mean) ** 2, 0) / diffs.length);
  return { mean, spread, minutes: diffs.length };
}

/** The offset that makes `b` read like `a`: its current offset plus what is left between them */
export const suggestedOffset = (calibration: Calibration, currentOffset: number) =>
  Math.round((currentOffset + calibration.mean) * 1000) / 1000;
