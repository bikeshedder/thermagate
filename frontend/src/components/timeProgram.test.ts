import { describe, expect, test } from "bun:test";
import type { CatalogParam } from "../contexts/catalog";
import type { ParamValue } from "../schema";
import { changedCycles, cycleParams, cycleText, factoryWeek, programOf, programState, weekOf } from "./timeProgram";

const range = (start: [number, number], end: [number, number]): ParamValue => ({
  Value: { TimeRange: { start: { hour: start[0], minute: start[1] }, end: { hour: end[0], minute: end[1] } } },
  at: 0,
  raw: [0, 0],
});

/** HC auto 2 as the real device has it: 06–08 and 16–22 on working days, 07–23 at the weekend */
const values: Record<string, ParamValue> = {};
for (const name of cycleParams("hc_auto_2")) values[name] = { Value: null, at: 0, raw: [0x80, 0x00] };
for (const day of ["mon", "tue", "wed", "thu", "fri"]) {
  values[`hc_auto_2_${day}_1`] = range([6, 0], [8, 0]);
  values[`hc_auto_2_${day}_2`] = range([16, 0], [22, 0]);
}
for (const day of ["sat", "sun"]) values[`hc_auto_2_${day}_1`] = range([7, 0], [23, 0]);
const value = (name: string) => values[name];

describe("time programs", () => {
  test("the program of a page's params", () => {
    expect(programOf(["room_temp_target_1", "hc_auto_2_mon_1"])).toBe("hc_auto_2");
    expect(programOf(["circulation_sun_3"])).toBe("circulation");
    expect(programOf(["party"])).toBeUndefined();
    expect(cycleParams("dhw_auto_1")).toHaveLength(21);
  });

  test("the device's week: three fixed periods a day, unset ones off", () => {
    const week = weekOf("hc_auto_2", value);
    expect(week.mon).toEqual([
      { start: "06:00", end: "08:00" },
      { start: "16:00", end: "22:00" },
      { start: "00:00", end: "00:00", off: true },
    ]);
    expect(week.sun.map((c) => !!c.off)).toEqual([false, true, true]);
    // 24:00 is the day's end
    expect(weekOf("x", (n) => (n === "x_mon_1" ? range([0, 0], [24, 0]) : undefined)).mon[0]).toEqual({ start: "00:00", end: "24:00" });
  });

  test("loading until every cycle is read; a missing answer wins", () => {
    expect(programState("hc_auto_2", value)).toBe("ready");
    expect(programState("hc_auto_2", (n) => (n === "hc_auto_2_tue_3" ? "Loading" : value(n)))).toBe("loading");
    expect(programState("hc_auto_2", (n) => (n === "hc_auto_2_wed_1" ? undefined : value(n)))).toBe("loading");
    expect(programState("hc_auto_2", (n) => (n === "hc_auto_2_tue_3" ? "NoAnswer" : value(n)))).toBe("noAnswer");
  });

  test("only the cycles that differ are written", () => {
    const device = weekOf("hc_auto_2", value);
    expect(changedCycles("hc_auto_2", device, device)).toEqual([]);
    const draft = structuredClone(device);
    draft.mon[1] = { start: "16:00", end: "22:30" };
    draft.sat[2] = { start: "12:00", end: "13:00" };
    draft.sun[0] = { ...draft.sun[0]!, off: true };
    // an off period's times don't matter
    draft.tue[2] = { start: "10:00", end: "11:00", off: true };
    expect(changedCycles("hc_auto_2", device, draft)).toEqual([
      { param: "hc_auto_2_mon_2", value: "16:00-22:30" },
      { param: "hc_auto_2_sat_3", value: "12:00-13:00" },
      { param: "hc_auto_2_sun_1", value: "" },
    ]);
    expect(cycleText(undefined)).toBe("");
  });

  test("factory settings from the catalog: 00:00–00:00 and none are off", () => {
    const param = (start: [number, number] | null, end: [number, number] = [0, 0]): CatalogParam => ({
      id: 0,
      name: "",
      label: { en: "", de: "" },
      read: true,
      write: true,
      type: { TimeRange: { default: start ? { start: { hour: start[0], minute: start[1] }, end: { hour: end[0], minute: end[1] } } : null } },
    });
    const week = factoryWeek("hc_auto_1", (n) => (n.endsWith("_1") ? param([6, 0], [22, 0]) : n.endsWith("_2") ? param([0, 0]) : param(null)));
    expect(week.wed).toEqual([
      { start: "06:00", end: "22:00" },
      { start: "00:00", end: "00:00", off: true },
      { start: "00:00", end: "00:00", off: true },
    ]);
  });
});
