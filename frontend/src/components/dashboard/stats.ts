import z from "zod";
import { apiUrl } from "../../config";
import { Value } from "../../schema";

/**
 * The gateway's statistics: summaries of a range or of each day, series of
 * measurements and the changes of states. Times are unix seconds.
 */

const MinAvgMax = z.object({ min: z.number(), avg: z.number(), max: z.number() });

/** kWh by the heat pump's mode; unknown: while the gateway didn't know the mode */
const ByMode = z.object({
  heating: z.number(),
  hotWater: z.number(),
  cooling: z.number(),
  defrost: z.number(),
  standby: z.number(),
  unknown: z.number(),
});
export type ByMode = z.infer<typeof ByMode>;

/** A part of the heat pump a meter measures */
export const Part = z.enum(["outdoor_unit", "indoor_unit", "backup_heater"]);
export type Part = z.infer<typeof Part>;

/** The heat of a range and its COPs with the metered electricity */
const HeatFigures = z.object({
  /** kWh of heat, standby as 0 */
  heat: z.number().nullable(),
  heatByMode: ByMode,
  /** heat ÷ total, defrosts included */
  cop: z.number().nullable(),
  /** each defrost counted in the mode it interrupted */
  copByMode: z.object({
    heating: z.number().nullable(),
    hotWater: z.number().nullable(),
    cooling: z.number().nullable(),
  }),
});
export type HeatFigures = z.infer<typeof HeatFigures>;

/** The metered electricity and the heat it made – only with a meter */
const Electricity = HeatFigures.extend({
  parts: z.array(Part),
  missing: z.array(Part),
  /** kWh of all meters */
  total: z.number().nullable(),
  byMode: ByMode,
  /** The same from the external pair (`[[heat_meter]]`), if it was recorded */
  ext: HeatFigures.optional(),
});
export type Electricity = z.infer<typeof Electricity>;

export const Summary = z.object({
  from: z.number(),
  to: z.number(),
  compressor: z
    .object({
      /** Seconds it ran */
      runtime: z.number(),
      starts: z.number(),
      /** Seconds per start */
      averageRun: z.number().nullable(),
      /** When the current run began, if it runs at the end of the range */
      runningSince: z.number().nullable(),
    })
    .nullable(),
  defrosts: z.number().nullable(),
  hotWaterCycles: z.number().nullable(),
  /** How much each counter rose (kWh, h) */
  counters: z.record(z.string(), z.number()),
  /** Heat ÷ electrical energy, from the counters (whole kWh) */
  cop: z.number().nullable(),
  /** kWh of the backup heater */
  backupHeater: z.number().nullable(),
  /** kWh of heat worked out from volume flow and delta T */
  heatEstimate: z.number().nullable(),
  outsideTemp: MinAvgMax.nullable(),
  deltaT: MinAvgMax.nullable(),
  electricity: Electricity.optional(),
  /** kWh lost outside the compressor's runs, from the heat meter's pair: offset included until it is calibrated */
  standbyLoss: z.number().optional(),
});
export type Summary = z.infer<typeof Summary>;

/** A part of a cycle – a defrost or the run between defrosts – or the whole cycle */
export const Run = z.object({
  start: z.number(),
  /** null while it runs */
  stop: z.number().nullable(),
  /** The run-on's end; null while it goes on */
  end: z.number().nullable(),
  /** Heating, HotWater or Cooling; a part that is a defrost: Defrost */
  mode: z.string().nullable(),
  defrosts: z.number(),
  /** kWh */
  heat: z.number().nullable(),
  /** kWh the meters counted */
  electricity: z.number().nullable(),
  cop: z.number().nullable(),
  /** From the external pair, if it was recorded */
  heatExt: z.number().nullable(),
  copExt: z.number().nullable(),
});
export type Run = z.infer<typeof Run>;

/** A cycle of the compressor, from its start through the pump's run-on, defrosts included; `runs` its parts */
export const Cycle = Run.extend({ runs: z.array(Run) });
export type Cycle = z.infer<typeof Cycle>;

/** A stretch with the pump running and nothing heating: the delta Ts are the sensors' offsets */
export const StandbyPeriod = z.object({
  from: z.number(),
  to: z.number(),
  /** l/h */
  flow: z.number(),
  /** The heat pump's t-V − t-R */
  deltaT: z.number().nullable(),
  /** The external pair's */
  deltaTExt: z.number().nullable(),
  /** kW lost, from the external pair */
  lossExt: z.number().nullable(),
});
export type StandbyPeriod = z.infer<typeof StandbyPeriod>;

/** The standby periods from..to, oldest first */
export const fetchStandby = (from: number, to: number) => get("history/standby", { from, to }, z.array(StandbyPeriod));

export const Day = Summary.extend({ date: z.string() });
export type Day = z.infer<typeof Day>;

const Series = z.object({
  device: z.string(),
  param: z.string(),
  /** Bucket length in seconds */
  step: z.number(),
  /** [t, avg, min, max] */
  points: z.array(z.tuple([z.number(), z.number(), z.number(), z.number()])),
});
export type Series = z.infer<typeof Series>;

const States = z.object({
  device: z.string(),
  param: z.string(),
  initial: Value.optional(),
  /** null: unknown – the gateway wasn't running */
  changes: z.array(z.tuple([z.number(), Value])),
});
export type States = z.infer<typeof States>;

/**
 * The live COP's buckets as points (x in ms), the line broken where buckets
 * are missing: the live COP only has a value while the compressor runs
 */
export function copPoints(series: Series): { x: number; y: number }[] {
  const points: { x: number; y: number }[] = [];
  let last: number | undefined;
  for (const [time, avg] of series.points) {
    if (last !== undefined && time - last > series.step) points.push({ x: (last + series.step) * 1000, y: Number.NaN });
    points.push({ x: time * 1000, y: avg });
    last = time;
  }
  return points;
}

/**
 * The series on one time axis: every bucket time of any series. A series
 * without a bucket there keeps its last value within its own bucket, and is
 * NaN beyond it (the chart's line breaks): before it was recorded, or where
 * it wasn't
 */
export function align(series: Series[]): { times: number[]; values: number[][] } {
  const times = [...new Set(series.flatMap((s) => s.points.map((p) => p[0])))].sort((a, b) => a - b);
  const values = series.map((s) => {
    const byTime = new Map(s.points.map((p) => [p[0], p[1]]));
    let last: [number, number] | undefined;
    return times.map((t) => {
      const value = byTime.get(t);
      if (value !== undefined) last = [t, value];
      return last && t - last[0] < s.step ? last[1] : Number.NaN;
    });
  });
  return { times, values };
}

/** The smallest of the values that are known, `floor` at most */
export const lowest = (values: number[], floor = 0) => Math.min(floor, ...values.filter(Number.isFinite));

export const HOUR = 60 * 60;
export const DAY = 24 * HOUR;

export const now = () => Math.floor(Date.now() / 1000);

/** A route's JSON – null while the history is disabled or doesn't have it */
async function get<T>(route: string, query: Record<string, string | number>, schema: z.ZodType<T>): Promise<T | null> {
  const search = new URLSearchParams(Object.entries(query).map(([k, v]) => [k, String(v)]));
  const response = await fetch(apiUrl(`${route}?${search}`));
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
  const data = schema.safeParse(await response.json());
  if (!data.success) {
    console.warn(`Unsupported answer of ${route}:`, data.error);
    return null;
  }
  return data.data;
}

/** The statistics of from..to */
export const fetchSummary = (from: number, to: number) => get("history/summary", { from, to }, Summary);

/** The compressor's cycles that started from..to, oldest first */
export const fetchCycles = (from: number, to: number) => get("history/cycles", { from, to }, z.array(Cycle));

/** The statistics of each local day from..to touches */
export const fetchDaily = (from: number, to: number) => get("history/daily", { from, to }, z.array(Day));

/** Series of one device's params (device `derived` for heat_power, delta_t) */
export const fetchSeries = (device: string, params: string[], from: number, to: number) =>
  get("history/series", { device, param: params.join(","), from, to }, z.array(Series));

/** The changes of a state (mode, status_compressor) */
export const fetchStates = (device: string, param: string, from: number, to: number) => get("history/states", { device, param, from, to }, States);

/** A duration as a clock: 83 s → "01:23", 3 h 22 min 10 s → "3:22:10" */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  const two = (n: number) => String(n).padStart(2, "0");
  const [h, m] = [Math.floor(s / 3600), Math.floor((s % 3600) / 60)];
  return h > 0 ? `${h}:${two(m)}:${two(s % 60)}` : `${two(m)}:${two(s % 60)}`;
}

/** A COP axis ends here at the latest: an air-to-water heat pump stays below it, and higher values are artifacts (a run-on's heat over little electricity, a start's first minute) */
export const COP_AXIS_MAX = 8;

/** The top of a COP axis: automatic, or [COP_AXIS_MAX] if a value is above it – that one is cut off */
export function copAxisMax(series: { points: { y: number }[] }[]): number | undefined {
  return series.some((s) => s.points.some((p) => p.y > COP_AXIS_MAX)) ? COP_AXIS_MAX : undefined;
}
