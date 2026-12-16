import { expect, test } from "bun:test";
import { deviceId, hexId } from "./names";

test("device addresses as the gateway has them", () => {
  expect(deviceId("rocon")).toBe(0x10a);
  expect(deviceId("hg1")).toBe(0x180);
  expect(deviceId("hg8")).toBe(0x187);
  expect(deviceId("hc1")).toBe(0x300);
  expect(deviceId("hcm2")).toBe(0x601);
  expect(deviceId("outdoor")).toBe(0x500);
  expect(deviceId("tg")).toBe(0x6fe);
  expect(deviceId("hg9")).toBeUndefined();
  expect(deviceId("other")).toBeUndefined();
});

test("protocol IDs in hex", () => {
  expect(hexId(0x180, 3)).toBe("0x180");
  expect(hexId(0x13, 4)).toBe("0x0013");
});
