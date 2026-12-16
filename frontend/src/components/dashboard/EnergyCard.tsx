import { BarChart, Card, DescriptionList, Skeleton, Stack, Text, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { ChartColumn as ChartColumnIcon } from "lucide";
import { Loading, Show, createMemo } from "solid-js";
import { t } from "../../i18n";
import { useNow } from "./live";
import { DAY, type Day, fetchDaily } from "./stats";

/** Below this much electrical energy (whole kWh) a COP from the counters says too little */
const MIN_COP_KWH = 5;

/** Local midnight `days` before the day of `time` (unix seconds) */
function midnight(time: number, days = 0): number {
  const day = new Date(time * 1000);
  day.setHours(0, 0, 0, 0);
  day.setDate(day.getDate() - days);
  return Math.floor(day.getTime() / 1000);
}

/** The local date of a moment as the API writes it: "2026-12-16" */
const isoDate = (time: number) => {
  const d = new Date(time * 1000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};

/** The heat of the last seven days, for heating and hot water, and the electricity it took */
export function EnergyCard(): JSX.Element {
  const time = useNow(600);
  const days = createMemo(async () => {
    const to = time();
    const from = midnight(to, 6);
    const list = await fetchDaily(from, to).catch(() => null);
    return list?.length ? { from, list } : null;
  });
  return (
    <Card title={t("dashboard.energy.title")} subtitle={t("dashboard.energy.unit")} icon={ChartColumnIcon} level={2}>
      <Loading fallback={<Skeleton lines={6} />}>
        <Show when={days()} fallback={<Text tone="muted">{t("dashboard.energy.empty")}</Text>}>
          {(d) => <EnergyChart from={d().from} days={d().list} />}
        </Show>
      </Loading>
    </Card>
  );
}

function EnergyChart(props: { from: number; days: Day[] }): JSX.Element {
  const locale = useLocale();
  const kwh = (value: number) => t("units.kilowattHour", { value: locale.number(value, { maximumFractionDigits: 0 }) });
  const byDate = () => new Map(props.days.map((d) => [d.date, d]));
  const items = () =>
    Array.from({ length: 7 }, (_, i) => {
      const start = props.from + i * DAY + 2 * 3600; // past a change of clocks
      const day = byDate().get(isoDate(start));
      const heating = day?.counters.energy_hp_heating ?? 0;
      const hotWater = day?.counters.energy_hot_water ?? 0;
      return {
        key: isoDate(start),
        label: new Intl.DateTimeFormat(locale.tag(), { weekday: "short" }).format(new Date(start * 1000)),
        value: day ? heating + hotWater : undefined,
        segments: [
          { label: t("dashboard.energy.heating"), value: heating, tone: "warning" },
          { label: t("dashboard.energy.hotWater"), value: hotWater, tone: "success" },
        ],
      };
    });
  const sum = (key: string) => props.days.reduce((total, d) => total + (d.counters[key] ?? 0), 0);
  const heat = () => sum("energy_hp_heating") + sum("energy_hot_water");
  const electrical = () => sum("energy_electrical");
  const cop = () => (electrical() >= MIN_COP_KWH ? locale.number(heat() / electrical(), { maximumFractionDigits: 1, minimumFractionDigits: 1 }) : "–");
  return (
    <Stack gap={4}>
      <BarChart label={t("dashboard.energy.title")} items={items()} orientation="columns" format={(v) => locale.number(v, { maximumFractionDigits: 0 })} selected={items()[6].key} />
      <DescriptionList
        items={[
          { label: t("dashboard.energy.heat7d"), value: kwh(heat()) },
          { label: t("dashboard.energy.electrical7d"), value: kwh(electrical()) },
          { label: t("dashboard.energy.cop7d"), value: cop() },
        ]}
      />
    </Stack>
  );
}
