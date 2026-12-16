import type { ParamValue } from "../schema";

/*
 * A span of days as the RoCon keeps it – the Holiday and Public holiday
 * programs: day, month and year (2000 + n, 0 … 49) of the first and the last
 * day, one param each (holiday_begin_day … holiday_end_year).
 */

const PARTS = ["begin_day", "begin_month", "begin_year", "end_day", "end_month", "end_year"] as const;
type Part = (typeof PARTS)[number];

/** The program a page's params belong to: "holiday" from holiday_begin_day */
export function spanProgramOf(names: readonly string[]): string | undefined {
  for (const name of names) {
    const match = /^(.+)_begin_day$/.exec(name);
    if (match) return match[1];
  }
  return undefined;
}

export const spanParams = (program: string) => PARTS.map((part) => `${program}_${part}`);

/** A whole number param's value – undefined while it isn't known */
function numberOf(state: ParamValue | undefined): number | undefined {
  if (typeof state !== "object" || !state.Value) return undefined;
  const v = state.Value;
  const n = "I8" in v ? v.I8 : "I16" in v ? v.I16 : "U16" in v ? v.U16 : undefined;
  return n ?? undefined;
}

const pad = (n: number) => String(n).padStart(2, "0");

/** A day as an ISO date – undefined when it is none (day 0, month 0, a 31st of February …) */
function isoOf(day: number, month: number, year: number): string | undefined {
  if (day < 1 || month < 1 || month > 12 || year < 0 || year > 49) return undefined;
  const date = new Date(2000 + year, month - 1, day, 12);
  if (date.getDate() !== day || date.getMonth() !== month - 1) return undefined;
  return `${2000 + year}-${pad(month)}-${pad(day)}`;
}

/** Where the span's values stand */
export type SpanState = "ready" | "loading" | "noAnswer";

export function spanState(program: string, value: (name: string) => ParamValue | undefined): SpanState {
  const states = spanParams(program).map(value);
  if (states.includes("NoAnswer")) return "noAnswer";
  return states.every((s) => typeof s === "object") ? "ready" : "loading";
}

/** The span the device has – null when it holds none: a part that is no date, or an end before the start */
export function spanOf(program: string, value: (name: string) => ParamValue | undefined): { start: string; end: string } | null {
  const [bd, bm, by, ed, em, ey] = spanParams(program).map((name) => numberOf(value(name)));
  if ([bd, bm, by, ed, em, ey].some((n) => n === undefined)) return null;
  const start = isoOf(bd!, bm!, by!);
  const end = isoOf(ed!, em!, ey!);
  return start && end && start <= end ? { start, end } : null;
}

/** The writes that give the device a span: only the parts that differ from what it has */
export function spanWrites(
  program: string,
  value: (name: string) => ParamValue | undefined,
  span: { start: string; end: string },
): { param: string; value: string }[] {
  const [sy, sm, sd] = span.start.split("-").map(Number);
  const [ey, em, ed] = span.end.split("-").map(Number);
  const wanted: Record<Part, number> = {
    begin_day: sd!,
    begin_month: sm!,
    begin_year: sy! - 2000,
    end_day: ed!,
    end_month: em!,
    end_year: ey! - 2000,
  };
  return PARTS.flatMap((part) => {
    const param = `${program}_${part}`;
    return numberOf(value(param)) === wanted[part] ? [] : [{ param, value: String(wanted[part]) }];
  });
}
