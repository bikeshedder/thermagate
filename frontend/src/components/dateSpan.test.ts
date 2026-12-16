import { describe, expect, test } from "bun:test";
import type { ParamValue } from "../schema";
import { spanOf, spanProgramOf, spanState, spanWrites } from "./dateSpan";

const i8 = (n: number): ParamValue => ({ Value: { I8: n }, at: 0, raw: [0, n & 0xff] });
const values = (v: Record<string, number>) => (name: string) => (name in v ? i8(v[name]!) : undefined);

describe("date spans", () => {
  test("the program of a page's params", () => {
    expect(spanProgramOf(["room_temp_absent", "public_holiday_begin_day"])).toBe("public_holiday");
    expect(spanProgramOf(["party"])).toBeUndefined();
  });

  const august = { holiday_begin_day: 25, holiday_begin_month: 8, holiday_begin_year: 26, holiday_end_day: 2, holiday_end_month: 9, holiday_end_year: 26 };

  test("a span the device holds", () => {
    expect(spanOf("holiday", values(august))).toEqual({ start: "2026-08-25", end: "2026-09-02" });
    expect(spanState("holiday", values(august))).toBe("ready");
  });

  test("none: what the real device has now (end day 0, end before start), an impossible date, missing parts", () => {
    const real = { holiday_begin_day: 1, holiday_begin_month: 1, holiday_begin_year: 12, holiday_end_day: 0, holiday_end_month: 12, holiday_end_year: 11 };
    expect(spanOf("holiday", values(real))).toBeNull();
    expect(spanOf("holiday", values({ ...august, holiday_end_day: 31, holiday_end_month: 2 }))).toBeNull();
    expect(spanOf("holiday", values({ ...august, holiday_end_year: 25 }))).toBeNull();
    const { holiday_end_year: _, ...missing } = august;
    expect(spanOf("holiday", values(missing))).toBeNull();
    expect(spanState("holiday", values(missing))).toBe("loading");
  });

  test("only the parts that differ are written", () => {
    expect(spanWrites("holiday", values(august), { start: "2026-08-25", end: "2026-09-02" })).toEqual([]);
    expect(spanWrites("holiday", values(august), { start: "2026-08-25", end: "2026-09-06" })).toEqual([{ param: "holiday_end_day", value: "6" }]);
    expect(spanWrites("holiday", values({}), { start: "2027-01-01", end: "2027-01-01" })).toHaveLength(6);
  });
});
