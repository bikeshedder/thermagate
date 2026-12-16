import { apiUrl } from "../config";
import type { CatalogParam } from "../contexts/catalog";
import type { Value } from "../schema";

/** Who changed a setting, as the gateway records it */
export type ChangeSource = "web" | "homeAssistant" | "bus" | "detected";

/** A change of a setting: old and new value, when (unix seconds) and by whom */
export type SettingChange = { t: number; old: Value | null; new: Value | null; source: ChangeSource | null };

/**
 * What the gateway's history keeps of a param:
 * - settings: every change of a writable param
 * - series: min/avg/max per bucket of a recorded measurement – `[t, avg, min, max]`, t in unix seconds
 * - states: the changes of a recorded on/off or enum param (null: unknown, the gateway wasn't running)
 * - notRecorded: nothing: the gateway records only the values of the Information and statistics menus
 * - disabled: the gateway keeps no history at all
 */
export type History =
  | { kind: "settings"; changes: SettingChange[] }
  | { kind: "series"; points: [number, number, number, number][] }
  | { kind: "states"; initial: Value | null; changes: [number, Value | null][] }
  | { kind: "notRecorded" }
  | { kind: "disabled" };

/** The history a param has, by its type: settings for writable ones, states for on/off and enums, else a series */
export function historyKind(param: CatalogParam): "settings" | "series" | "states" {
  if (param.write) return "settings";
  const type = param.type;
  return "Bool" in type || "Enum8" in type || "Enum16" in type ? "states" : "series";
}

const DAY = 24 * 60 * 60;

/** A param's history of the last 24 hours (settings: the last 50 changes, however old) */
export async function fetchHistory(device: string, param: CatalogParam): Promise<History> {
  const kind = historyKind(param);
  const now = Math.floor(Date.now() / 1000);
  const query = new URLSearchParams({ device, param: param.name });
  if (kind === "settings") query.set("limit", "50");
  else query.set("from", String(now - DAY));
  const route = { settings: "settings_log", series: "history/series", states: "history/states" }[kind];
  const response = await fetch(apiUrl(`${route}?${query}`));
  if (response.status === 404) {
    // the gateway says which: the history is off, or the param isn't recorded
    const text = await response.text();
    return /disabled/i.test(text) ? { kind: "disabled" } : { kind: "notRecorded" };
  }
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
  const data = await response.json();
  if (kind === "settings") return { kind, changes: data as SettingChange[] };
  if (kind === "states") {
    const initial = data.initial ?? null;
    const changes = data.changes ?? [];
    // nothing known at all: not recorded (a recorded state has one at the start)
    return initial === null && !changes.length ? { kind: "notRecorded" } : { kind, initial, changes };
  }
  const points = (data as { points: [number, number, number, number][] }[])[0]?.points ?? [];
  return points.length ? { kind, points } : { kind: "notRecorded" };
}
