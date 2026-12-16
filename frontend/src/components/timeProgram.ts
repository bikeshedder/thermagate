import type { WeekScheduleCycle, WeekScheduleDay, WeekScheduleValue } from "@kiesel-ui/kiesel";
import type { CatalogParam } from "../contexts/catalog";
import type { ParamValue } from "../schema";

/*
 * A time program as the RoCon keeps it – three switching cycles a day, one
 * param each (hc_auto_1_mon_1 … hc_auto_1_sun_3) – and as WeekSchedule edits
 * it: a week of fixed periods. Cycle n of a day is period n; one that isn't
 * set (the bus's 0x80, `null`) is a period that is off.
 */

export const DAYS: readonly WeekScheduleDay[] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
/** Switching cycles a day */
export const CYCLES = 3;

type ClockTime = { hour: number; minute: number };
const pad = (n: number) => String(n).padStart(2, "0");
const clock = (time: ClockTime) => `${pad(time.hour)}:${pad(time.minute)}`;
const OFF: WeekScheduleCycle = { start: "00:00", end: "00:00", off: true };

/** The program a page's params belong to: "hc_auto_1" from hc_auto_1_mon_1 – undefined without a day's cycle among them */
export function programOf(names: readonly string[]): string | undefined {
  for (const name of names) {
    const match = /^(.+)_(mon|tue|wed|thu|fri|sat|sun)_[1-3]$/.exec(name);
    if (match) return match[1];
  }
  return undefined;
}

/** The param of a day's cycle n (1 … 3) */
export const cycleParam = (program: string, day: WeekScheduleDay, n: number) => `${program}_${day}_${n}`;

/** Every cycle param of a program, Monday's first */
export const cycleParams = (program: string) => DAYS.flatMap((day) => Array.from({ length: CYCLES }, (_, i) => cycleParam(program, day, i + 1)));

/** A time range as the bus sends it, as a period: one that isn't set – or 00:00–00:00, the catalog's "unused" – is off */
function cycleOf(range: { start: ClockTime; end: ClockTime } | null | undefined): WeekScheduleCycle {
  if (!range) return { ...OFF };
  const start = clock(range.start);
  const end = clock(range.end);
  return start === "00:00" && end === "00:00" ? { ...OFF } : { start, end };
}

/** Where the program's values stand: all read, some still coming, or one the device didn't answer */
export type ProgramState = "ready" | "loading" | "noAnswer";

/** The state of a program's values (`value(name)` is the param's latest state) */
export function programState(program: string, value: (name: string) => ParamValue | undefined): ProgramState {
  const states = cycleParams(program).map(value);
  if (states.includes("NoAnswer")) return "noAnswer";
  return states.every((s) => typeof s === "object") ? "ready" : "loading";
}

/** The week the device has: each day its three cycles, those not (yet) read off */
export function weekOf(program: string, value: (name: string) => ParamValue | undefined): WeekScheduleValue {
  const week = {} as WeekScheduleValue;
  for (const day of DAYS)
    week[day] = Array.from({ length: CYCLES }, (_, i) => {
      const state = value(cycleParam(program, day, i + 1));
      const v = typeof state === "object" ? state.Value : null;
      return cycleOf(v && "TimeRange" in v ? v.TimeRange : null);
    });
  return week;
}

/** The week of the factory settings – the catalog's defaults */
export function factoryWeek(program: string, params: (name: string) => CatalogParam | undefined): WeekScheduleValue {
  const week = {} as WeekScheduleValue;
  for (const day of DAYS)
    week[day] = Array.from({ length: CYCLES }, (_, i) => {
      const type = params(cycleParam(program, day, i + 1))?.type;
      return cycleOf(type && "TimeRange" in type ? type.TimeRange.default : null);
    });
  return week;
}

/** A period as the gateway writes it: "06:00-22:00", "" for one that is off */
export const cycleText = (c: WeekScheduleCycle | undefined) => (!c || c.off ? "" : `${c.start}-${c.end}`);

/** The writes that make the device's week the draft: only the cycles that differ, Monday's first */
export function changedCycles(program: string, device: WeekScheduleValue, draft: WeekScheduleValue): { param: string; value: string }[] {
  return DAYS.flatMap((day) =>
    Array.from({ length: CYCLES }, (_, i) => {
      const value = cycleText(draft[day]?.[i]);
      return value === cycleText(device[day]?.[i]) ? [] : [{ param: cycleParam(program, day, i + 1), value }];
    }).flat(),
  );
}
