import {
  ChartColumn as ChartColumnIcon,
  CalendarClock as CalendarClockIcon,
  Flame as FlameIcon,
  Gauge as GaugeIcon,
  Snowflake as SnowflakeIcon,
  Wrench as WrenchIcon,
  FileText as FileTextIcon,
  Info as InfoIcon,
  type IconNode,
  Settings as SettingsIcon,
  SlidersHorizontal as SlidersHorizontalIcon,
  User as UserIcon,
} from "lucide";

/** Devices as the bus knows them – the backend sends their lower-case key */
export const DEVICES = ["RoCon", "RoCon2", "TG", "G1", "HG1", "HC1", "HCM1", "HC2", "HCM2", "Outdoor"];

const DEVICE_NAMES = new Map([...DEVICES, "HCX", "HCMX"].map((name) => [name.toLowerCase(), name]));

/** A device key ("rocon", "hc3") written as the device is named ("RoCon", "HC3") */
export function deviceName(key: string): string {
  return DEVICE_NAMES.get(key) ?? key.toUpperCase();
}

/** Fixed addresses of the devices that are one of a kind */
const DEVICE_IDS = new Map([
  ["rocon", 0x10a],
  ["hcx", 0x379],
  ["outdoor", 0x500],
  ["hcmx", 0x679],
  ["g1", 0x69d],
  ["rocon2", 0x69e],
  ["tg", 0x6fe],
]);
/** The numbered devices: their first address (HG1 0x180 … HG8 0x187) and how many there are */
const DEVICE_RANGES: [RegExp, number, number][] = [
  [/^hg(\d+)$/, 0x180, 8],
  [/^hcm(\d+)$/, 0x600, 16],
  [/^hc(\d+)$/, 0x300, 16],
];

/** A device's CAN address by its key ("hg1" → 0x180) – as the gateway's device list has them */
export function deviceId(key: string): number | undefined {
  const fixed = DEVICE_IDS.get(key);
  if (fixed !== undefined) return fixed;
  for (const [pattern, first, count] of DEVICE_RANGES) {
    const n = Number(pattern.exec(key)?.[1]);
    if (n >= 1 && n <= count) return first + n - 1;
  }
  return undefined;
}

/** A protocol ID as the bus writes it: "0x180" for a device, "0x0013" for a param */
export function hexId(id: number, digits: number): string {
  return `0x${id.toString(16).padStart(digits, "0")}`;
}

/** A page's name from the last segment of its path: "time-program/hot-water-auto-1" → "Hot Water Auto 1" */
export function pageName(path: string): string {
  const segment = path.split("/").at(-1) || path;
  if (segment === "cop") return "CoP";
  return segment
    .split("-")
    .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
    .join(" ");
}

const AREA_ICON: Record<string, IconNode> = {
  user: UserIcon,
  "time-program": CalendarClockIcon,
  settings: SettingsIcon,
  configuration: SlidersHorizontalIcon,
  information: InfoIcon,
  statistics: ChartColumnIcon,
  system: SettingsIcon,
  sensors: GaugeIcon,
  "hc-config": SlidersHorizontalIcon,
  heating: FlameIcon,
  cooling: SnowflakeIcon,
  special: WrenchIcon,
};

/** A page's icon: the one of its area (the first segment of its path within its section) */
export function pageIcon(path: string): IconNode {
  return AREA_ICON[path.split("/")[0]!] ?? FileTextIcon;
}
