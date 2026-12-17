import type { MeterSegment } from "@kiesel-ui/kiesel";
import { t } from "../../i18n";
import type { ByMode } from "./stats";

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
