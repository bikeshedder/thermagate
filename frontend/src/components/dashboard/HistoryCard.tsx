import { Card, SegmentedControl, Skeleton, Stack, Text, type TimeBand, TimeChart, useDevice, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { ChartLine as ChartLineIcon } from "lucide";
import { Loading, Show, createMemo, createSignal } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { codeOf, useNow } from "./live";
import { DAY, type Series, type States, fetchSeries, fetchStates } from "./stats";

type Range = "day" | "week" | "month";
const SPAN: Record<Range, number> = { day: DAY, week: 7 * DAY, month: 30 * DAY };

/** The lines: param of HG1, its label and tone */
const LINES = [
  { param: "feed_temperature_current", label: "dashboard.history.supply", tone: "warning" },
  { param: "return_flow_temp", label: "dashboard.history.return", tone: "info" },
  { param: "hot_water_temp_current", label: "dashboard.history.hotWater", tone: "success" },
  { param: "outside_temp", label: "dashboard.history.outside", tone: "neutral" },
] as const;

/** The tone of each mode in the band; the others are neutral */
const MODE_TONE: Record<string, string> = {
  Heating: "warning",
  HotWater: "success",
  Defrost: "accent",
  Cooling: "info",
};

type Data = {
  times: number[];
  series: { label: string; values: number[]; tone: string }[];
  bands: TimeBand[];
};

/**
 * The series on one time axis: every bucket time of any series, a series
 * without a bucket there keeping its last value
 */
function align(series: Series[]): { times: number[]; values: number[][] } {
  const times = [...new Set(series.flatMap((s) => s.points.map((p) => p[0])))].sort((a, b) => a - b);
  const values = series.map((s) => {
    const byTime = new Map(s.points.map((p) => [p[0], p[1]]));
    let last = s.points[0]?.[1] ?? 0;
    return times.map((t) => (last = byTime.get(t) ?? last));
  });
  return { times, values };
}

/** The mode's spans from..to (unix seconds), as bands in ms */
function modeBands(states: States | null, from: number, to: number, label: (code: string | undefined) => string): TimeBand[] {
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

/** The temperatures of the last day, week or month, with what the heat pump did */
export function HistoryCard(): JSX.Element {
  const [range, setRange] = createSignal<Range>("day");
  const { params } = useCatalog();
  const locale = useLocale();
  const device = useDevice();
  const time = useNow(300);
  const modeLabel = (code: string | undefined) => {
    const variant = variantsOf(params().get("mode")).find((v) => v.code === code);
    return variant ? localized(variant.label, language()) : (code ?? "");
  };
  const raw = createMemo(async () => {
    const to = time();
    const from = to - SPAN[range()];
    const [series, states] = await Promise.all([
      fetchSeries(
        "hg1",
        LINES.map((l) => l.param),
        from,
        to,
      ),
      fetchStates("hg1", "mode", from, to),
    ]).catch(() => [null, null] as const);
    return { series, states, from, to };
  });
  const data = createMemo((): Data | null => {
    const { series, states, from, to } = raw();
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
      bands: modeBands(states, from, to, modeLabel),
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
                min={Math.floor(Math.min(0, ...d().series.flatMap((s) => s.values)) / 5) * 5}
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
