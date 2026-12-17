import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { ENUM_ICONS } from "./enumIcons";

test("every icon data/enums.csv names is known", () => {
  const csv = readFileSync(new URL("../../../data/enums.csv", import.meta.url), "utf8");
  const [header, ...rows] = csv.trim().split("\n");
  const column = header!.split(",").indexOf("icon");
  expect(column).toBeGreaterThan(0);
  // the icon column comes after the quoted descriptions: split outside quotes
  const icons = rows.map((row) => row.match(/("([^"]|"")*"|[^,]*)(,|$)/g)!.map((cell) => cell.replace(/,$/, ""))[column]).filter(Boolean);
  expect(icons.length).toBeGreaterThan(0);
  for (const icon of icons) expect(ENUM_ICONS).toHaveProperty([icon!]);
});
