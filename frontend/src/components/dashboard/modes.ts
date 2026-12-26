import type { MeterSegment, TimeBand } from "@kiesel-ui/kiesel";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { codeOf } from "./live";
import { type Changes, modeSpans } from "./spans";
import type { ByMode, States } from "./stats";
import type { Value } from "../../schema";

/** The parts of kWh by mode, for a bar: the ones there were, in a fixed order */
export function modeSegments(byMode: ByMode): MeterSegment[] {
  const segments: MeterSegment[] = [
    { label: t("dashboard.energy.heating"), value: byMode.heating, tone: "warning" },
    { label: t("dashboard.energy.hotWater"), value: byMode.hotWater, tone: "success" },
    { label: t("dashboard.energy.cooling"), value: byMode.cooling, tone: "info" },
    { label: t("dashboard.energy.defrost"), value: byMode.defrost, tone: "accent" },
    { label: t("dashboard.energy.standby"), value: byMode.standby, tone: "neutral" },
    { label: t("dashboard.energy.unknown"), value: byMode.unknown, tone: "unknown", pattern: "hatched" },
  ];
  return segments.filter((s) => s.value > 0);
}

/** The tone of each mode in the band; the others are neutral */
const MODE_TONE: Record<string, string> = {
  Heating: "warning",
  HotWater: "success",
  Defrost: "accent",
  Cooling: "info",
};

/** The heat pump's mode in the current language, from its code */
export function useModeLabel(): (code: string | undefined) => string {
  const { params } = useCatalog();
  return (code) => {
    const variant = variantsOf(params().get("mode")).find((v) => v.code === code);
    return variant ? localized(variant.label, language()) : (code ?? "");
  };
}

/** A state's changes from `from` on, `undefined` while unknown */
function changesOf<T>(states: States | null, from: number, of: (v: NonNullable<Value>) => T | undefined): Changes<T> {
  if (!states) return [];
  const value = (v: Value | undefined) => (v == null ? undefined : of(v));
  return [[from, value(states.initial)], ...states.changes.map(([t, v]): [number, T | undefined] => [t, value(v)])];
}

/**
 * The mode's spans from..to (unix seconds), as bands in ms. A mode with a
 * request (heating, hot water …) while the compressor is off is faint: the
 * request is open, but the heat pump doesn't serve it
 */
export function modeBands(states: States | null, compressor: States | null, from: number, to: number, label: (code: string | undefined) => string): TimeBand[] {
  if (!states) return [];
  const modes = changesOf(states, from, (v) => codeOf(v) ?? "");
  const running = changesOf(compressor, from, (v) => ("Bool" in v ? (v.Bool ?? undefined) : undefined));
  return modeSpans(modes, running, to).map((s) => ({
    from: s.from * 1000,
    to: s.to * 1000,
    label: s.code === undefined ? t("dashboard.history.unknown") : label(s.code),
    tone: s.code === undefined ? "unknown" : (MODE_TONE[s.code] ?? "neutral"),
    ...(s.off ? { faint: true, detail: t("dashboard.history.compressorOff") } : {}),
  }));
}
