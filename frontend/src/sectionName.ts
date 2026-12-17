import { t } from "./i18n";
import type { Section } from "./sections";

/** A section's name: "Heat pump", "Mixer 1" */
export function sectionName(section: Section): string {
  return section.kind === "heatPump" ? t("app.nav.heatPump") : t("app.nav.mixer", { n: section.mixer });
}
