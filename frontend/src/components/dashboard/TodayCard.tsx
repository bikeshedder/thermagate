import { Card, DescriptionList, Meter, Skeleton, Stack, Text, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { CalendarCheck as CalendarCheckIcon } from "lucide";
import { Loading, Show, createMemo } from "solid-js";
import { t } from "../../i18n";
import { useNow } from "./live";
import { modeSegments } from "./modes";
import { type Summary, fetchSummary } from "./stats";

/** Local midnight before `time` (unix seconds) */
function midnight(time: number): number {
  const day = new Date(time * 1000);
  day.setHours(0, 0, 0, 0);
  return Math.floor(day.getTime() / 1000);
}

/** What the heat pump did today: run time, starts, defrosts, hot water, energy */
export function TodayCard(): JSX.Element {
  const time = useNow(60);
  const today = createMemo(() => fetchSummary(midnight(time()), time()).catch(() => null));
  return (
    <Card title={t("dashboard.today.title")} icon={CalendarCheckIcon} level={2}>
      <Loading fallback={<Skeleton lines={6} />}>
        <Show when={today()} fallback={<Text tone="muted">{t("dashboard.today.noHistory")}</Text>}>
          {(s) => <TodayList summary={s()} />}
        </Show>
      </Loading>
    </Card>
  );
}

function TodayList(props: { summary: Summary }): JSX.Element {
  const locale = useLocale();
  const kwh = (value: number | null | undefined, digits = 0) =>
    value == null ? "–" : t("units.kilowattHour", { value: locale.number(value, { maximumFractionDigits: digits }) });
  const count = (value: number | null | undefined) => (value == null ? "–" : locale.number(value));
  const s = () => props.summary;
  const items = () => [
    {
      label: t("dashboard.today.runtime"),
      value: s().compressor ? locale.timeSpan(Math.max(0, s().compressor!.runtime), 2) || "0" : "–",
    },
    { label: t("dashboard.today.starts"), value: count(s().compressor?.starts) },
    { label: t("dashboard.today.defrosts"), value: count(s().defrosts) },
    { label: t("dashboard.today.hotWaterCycles"), value: count(s().hotWaterCycles) },
    { label: t("dashboard.today.heating"), value: kwh(s().counters.energy_hp_heating) },
    { label: t("dashboard.today.hotWater"), value: kwh(s().counters.energy_hot_water) },
    {
      label: t("dashboard.today.electrical"),
      // the meter's, finer than the controller's whole kWh
      value: s().electricity ? kwh(s().electricity!.total, 1) : kwh(s().counters.energy_electrical),
    },
    { label: t("dashboard.today.backupHeater"), value: kwh(s().backupHeater, 1) },
  ];
  return (
    <Stack gap={4}>
      <DescriptionList items={items()} />
      <Show when={s().electricity}>
        {(e) => (
          <Show when={modeSegments(e().byMode).length > 0}>
            <Meter
              label={t("dashboard.today.byMode")}
              segments={modeSegments(e().byMode)}
              // the parts may add up to a little more than the rounded total: not over the top
              max={Math.max(
                e().total ?? 0,
                modeSegments(e().byMode).reduce((sum, x) => sum + x.value, 0),
                0.001,
              )}
              valueText={kwh(e().total, 1)}
            />
          </Show>
        )}
      </Show>
    </Stack>
  );
}
