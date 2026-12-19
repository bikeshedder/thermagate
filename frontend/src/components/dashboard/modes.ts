import type { MeterSegment, TimeBand } from "@kiesel-ui/kiesel";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { codeOf } from "./live";
import type { ByMode, States } from "./stats";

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

/** The mode's spans from..to (unix seconds), as bands in ms */
export function modeBands(states: States | null, from: number, to: number, label: (code: string | undefined) => string): TimeBand[] {
  if (!states) return [];
  const changes: [number, string | undefined, boolean][] = [
    [from, codeOf(states.initial ?? undefined), states.initial == null],
    ...states.changes.map(([t, v]): [number, string | undefined, boolean] => [t, codeOf(v ?? undefined), v == null]),
  ];
  return changes.map(([start, code, unknown], i) => ({
    from: start * 1000,
    to: (changes[i + 1]?.[0] ?? to) * 1000,
    label: unknown ? t("dashboard.history.unknown") : label(code),
    tone: unknown ? "unknown" : (MODE_TONE[code ?? ""] ?? "neutral"),
  }));
}
