import { Card, SegmentedControl, Skeleton, Stack, Text, type TimeBand, TimeChart, useDevice, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { ChartLine as ChartLineIcon } from "lucide";
import { Loading, Show, createMemo, createSignal } from "solid-js";
import { t } from "../../i18n";
import { useNow } from "./live";
import { modeBands, useModeLabel } from "./modes";
import { DAY, type Series, align, fetchSeries, lowest, fetchStates } from "./stats";

type Range = "day" | "week" | "month";
const SPAN: Record<Range, number> = { day: DAY, week: 7 * DAY, month: 30 * DAY };

/** The lines: param of HG1, its label and tone */
const LINES = [
  { param: "feed_temperature_current", label: "dashboard.history.supply", tone: "warning" },
  { param: "return_flow_temp", label: "dashboard.history.return", tone: "info" },
  { param: "hot_water_temp_current", label: "dashboard.history.hotWater", tone: "success" },
  { param: "outside_temp", label: "dashboard.history.outside", tone: "neutral" },
] as const;

type Data = {
  times: number[];
  series: { label: string; values: number[]; tone: string }[];
  bands: TimeBand[];
  /** The value axis' bottom: the lowest value rounded down to 5 */
  min: number;
};

/** The temperatures of the last day, week or month, with what the heat pump did */
export function HistoryCard(): JSX.Element {
  const [range, setRange] = createSignal<Range>("day");
  const locale = useLocale();
  const device = useDevice();
  const time = useNow(300);
  const modeLabel = useModeLabel();
  const raw = createMemo(async () => {
    const to = time();
    const from = to - SPAN[range()];
    const [series, states, compressor] = await Promise.all([
      fetchSeries(
        "hg1",
        LINES.map((l) => l.param),
        from,
        to,
      ),
      fetchStates("hg1", "mode", from, to),
      fetchStates("outdoor", "status_compressor", from, to),
    ]).catch(() => [null, null, null] as const);
    return { series, states, compressor, from, to };
  });
  const data = createMemo((): Data | null => {
    const { series, states, compressor, from, to } = raw();
    if (!series?.length) return null;
    const ordered = LINES.map((l) => series.find((s) => s.param === l.param)).filter((s): s is Series => !!s?.points.length);
    if (!ordered.length) return null;
    const { times, values } = align(ordered);
    return {
      times: times.map((s) => s * 1000),
      series: ordered.map((s, i) => {
        const line = LINES.find((l) => l.param === s.param)!;
        return { label: t(line.label), values: values[i], tone: line.tone };
      }),
      bands: modeBands(states, compressor, from, to, modeLabel),
      min: Math.floor(lowest(values.flat()) / 5) * 5,
    };
  });
  const celsius = (v: number) => t("units.celsius", { value: locale.number(v, { maximumFractionDigits: 1 }) });
  const timeFormat = (ms: number) => {
    const d = new Date(ms);
    return range() === "day" ? locale.time(d.getHours() * 60 + d.getMinutes()) : locale.dateTime(ms);
  };
  const options = () => [
    { value: "day" as const, label: t("dashboard.history.day") },
    { value: "week" as const, label: t("dashboard.history.week") },
    { value: "month" as const, label: t("dashboard.history.month") },
  ];

  const rangeControl = () => (
    <SegmentedControl label={t("dashboard.history.range")} hideLabel block={device.narrow()} options={options()} value={range()} onChange={setRange} />
  );

  return (
    <Card title={t("dashboard.history.title")} icon={ChartLineIcon} level={2} actions={device.narrow() ? undefined : rangeControl()}>
      <Stack>
        <Show when={device.narrow()}>{rangeControl()}</Show>
        <Loading fallback={<Skeleton lines={8} />}>
          <Show when={data()} fallback={<Text tone="muted">{t("dashboard.history.empty")}</Text>}>
            {(d) => (
              <TimeChart
                label={t("dashboard.history.title")}
                kind="line"
                times={d().times}
                series={d().series}
                bands={d().bands}
                min={d().min}
                format={celsius}
                timeFormat={timeFormat}
                height="240px"
              />
            )}
          </Show>
        </Loading>
      </Stack>
    </Card>
  );
}
