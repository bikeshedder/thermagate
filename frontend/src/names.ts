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

/** The path below /pages/ without slashes at either end ("" is the overview) */
export function normalizePath(path: string | undefined): string {
  return (path ?? "").replace(/^\/+|\/+$/g, "");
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

/** The path of a page's parent – "" for a top-level page */
export function parentPath(path: string): string {
  return path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
}

/** path is page or lies below it */
export function isWithin(path: string | undefined, page: string): boolean {
  return path !== undefined && (path === page || path.startsWith(`${page}/`));
}

/** The mixer a top-level page stands for ("mixer-2" → 2) – its pages are a section of their own */
export function mixerNumber(path: string): number | undefined {
  const match = /^mixer-(\d+)$/.exec(path);
  return match ? Number(match[1]) : undefined;
}

/** The page a navigation section starts at: "" (the heat pump) or a mixer's page */
export function sectionRoot(path: string): string {
  const first = path.split("/")[0];
  return mixerNumber(first) === undefined ? "" : first;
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

/** A page's icon: the one of its area (the first segment of its path below its section) */
export function pageIcon(path: string): IconNode {
  const root = sectionRoot(path);
  const area = (root ? path.slice(root.length + 1) : path).split("/")[0];
  return AREA_ICON[area] ?? FileTextIcon;
}
