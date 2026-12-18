import { expect, test } from "bun:test";
import { clock } from "./stats";

test("durations read as a clock", () => {
  expect(clock(83)).toBe("01:23");
  expect(clock(0)).toBe("00:00");
  expect(clock(3599)).toBe("59:59");
  expect(clock(3 * 3600 + 22 * 60 + 10)).toBe("3:22:10");
});
