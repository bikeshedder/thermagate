import { expect, test } from "bun:test";
import { expandPage, HEAT_PUMP, mixerOfDevice, pageHref, parseLocation } from "./sections";

test("page URLs per section", () => {
  expect(pageHref(HEAT_PUMP, "")).toBe("/heat-pump");
  expect(pageHref(HEAT_PUMP, "settings/system")).toBe("/heat-pump/settings/system");
  expect(pageHref({ kind: "mixer", mixer: 1 }, "time-program/party")).toBe("/mixer-1/time-program/party");
});

test("a URL's section and page", () => {
  expect(parseLocation("/heat-pump")).toEqual({ section: HEAT_PUMP, path: "" });
  expect(parseLocation("/heat-pump/settings/system/")).toEqual({ section: HEAT_PUMP, path: "settings/system" });
  expect(parseLocation("/mixer-2/heating")).toEqual({ section: { kind: "mixer", mixer: 2 }, path: "heating" });
  expect(parseLocation("/params")).toBeUndefined();
  expect(parseLocation("/heat-pumps")).toBeUndefined();
});

test("mixer numbers as in the RoCon menu", () => {
  expect(mixerOfDevice("hc2")).toBe(1);
  expect(mixerOfDevice("HCM3")).toBe(2);
  expect(mixerOfDevice("hc1")).toBeUndefined();
  expect(mixerOfDevice("hg1")).toBeUndefined();
});

test("a mixer page gets the mixer's devices", () => {
  const page = { path: "", params: [{ device: "hc", param: "operating_mode" }, { device: "hcm", param: "feed_temp_hc_current" }, { device: "hg1", param: "outside_temp" }] };
  expect(expandPage(page, 2).params).toEqual([
    { device: "hc3", param: "operating_mode" },
    { device: "hcm3", param: "feed_temp_hc_current" },
    { device: "hg1", param: "outside_temp" },
  ]);
});
