import { Card, Cluster, LineChart, type LineSeries, SegmentedControl, Skeleton, Stack, Text, TimeChart, useDevice, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Activity as ActivityIcon } from "lucide";
import { Loading, Match, Show, Switch, createMemo, createSignal } from "solid-js";
import { useCatalog } from "../../contexts/catalog";
import { t } from "../../i18n";
import { useNow } from "./live";
import { modeBands, useModeLabel } from "./modes";
import { DAY, type Day, align, copAxisMax, fetchDaily, fetchSeries, fetchStates } from "./stats";

type Range = "day" | "week";
/** Which COP of the 24 hours: the heat over the power at each moment, or over the run so far */
type Kind = "instant" | "run";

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

/** The COP: the live one of the last 24 hours, and each day's of the last 7 days – only with a meter */
export function CopCard(): JSX.Element {
  const [range, setRange] = createSignal<Range>("day");
  const device = useDevice();
  const options = () => [
    { value: "day" as const, label: t("dashboard.cop.day") },
    { value: "week" as const, label: t("dashboard.cop.week") },
  ];
  const [kind, setKind] = createSignal<Kind>("instant");
  const kinds = () => [
    { value: "instant" as const, label: t("dashboard.cop.instant") },
    { value: "run" as const, label: t("dashboard.cop.run") },
  ];
  const controls = () => (
    <>
      <Show when={range() === "day"}>
        <SegmentedControl label={t("dashboard.cop.kind")} hideLabel block={device.narrow()} options={kinds()} value={kind()} onChange={setKind} />
      </Show>
      <SegmentedControl label={t("dashboard.cop.range")} hideLabel block={device.narrow()} options={options()} value={range()} onChange={setRange} />
    </>
  );
  return (
    <Card
      title={t("dashboard.cop.title")}
      icon={ActivityIcon}
      level={2}
      actions={
        device.narrow() ? undefined : (
          <Cluster gap={4} align="center">
            {controls()}
          </Cluster>
        )
      }
    >
      <Stack>
        <Show when={device.narrow()}>{controls()}</Show>
        <Switch>
          <Match when={range() === "day"}>
            <LiveCop kind={kind()} />
          </Match>
          <Match when={range() === "week"}>
            <DailyCop />
          </Match>
        </Switch>
      </Stack>
    </Card>
  );
}

const copFormat = (locale: ReturnType<typeof useLocale>) => (v: number) => locale.number(v, { maximumFractionDigits: 1, minimumFractionDigits: 1 });

/** The live COPs of the last 24 hours – at each moment or of the run so far – with gaps between the runs */
function LiveCop(props: { kind: Kind }): JSX.Element {
  const locale = useLocale();
  const { catalog } = useCatalog();
  const ext = () => catalog().heatMeter != null;
  const time = useNow(300);
  const modeLabel = useModeLabel();
  const data = createMemo(async () => {
    const to = time();
    const from = to - DAY;
    const params = ext() ? ["cop_ext", "cop_run_ext", "cop", "cop_run"] : ["cop", "cop_run"];
    const [series, states, compressor] = await Promise.all([
      fetchSeries("derived", params, from, to),
      fetchStates("hg1", "mode", from, to),
      fetchStates("outdoor", "status_compressor", from, to),
    ]).catch(() => [null, null, null] as const);
    return { from, to, series: series ?? [], bands: modeBands(states, compressor, from, to, modeLabel) };
  });
  /** The kind's lines: the external pair's with the heat pump's beside it, or the heat pump's alone */
  const chart = createMemo(() => {
    const { from, to, series, bands } = data();
    const run = props.kind === "run" ? "_run" : "";
    const lines = ext()
      ? [
          { param: `cop${run}_ext`, label: t("dashboard.cop.title"), tone: "accent" },
          { param: `cop${run}`, label: t("dashboard.cop.rocon"), tone: "neutral" },
        ]
      : [{ param: `cop${run}`, label: t("dashboard.cop.title"), tone: "accent" }];
    const found = lines.flatMap((l) => {
      const s = series.find((x) => x.param === l.param);
      return s?.points.length ? [{ line: l, series: s }] : [];
    });
    const { times, values } = align(found.map((f) => f.series));
    // empty samples at both ends: the plot spans the whole 24 hours, the line breaking before and after the runs
    return {
      times: [from, ...times, to].map((s) => s * 1000),
      series: found.map((f, i) => ({ label: f.line.label, tone: f.line.tone, values: [Number.NaN, ...values[i], Number.NaN] })),
      bands,
    };
  });
  const timeFormat = (ms: number) => {
    const d = new Date(ms);
    return locale.time(d.getHours() * 60 + d.getMinutes());
  };
  return (
    <Loading fallback={<Skeleton lines={6} />}>
      <Show when={chart().series.length > 0} fallback={<Text tone="muted">{t("dashboard.cop.liveEmpty")}</Text>}>
        <TimeChart
          label={t("dashboard.cop.title")}
          kind="line"
          times={chart().times}
          series={chart().series}
          bands={chart().bands}
          max={copAxisMax(chart().series.flatMap((s) => s.values))}
          format={copFormat(locale)}
          timeFormat={timeFormat}
          height="240px"
        />
      </Show>
    </Loading>
  );
}

/** Each day's COP of the last 7 days: overall, heating and hot water */
function DailyCop(): JSX.Element {
  const locale = useLocale();
  const { catalog } = useCatalog();
  const ext = () => catalog().heatMeter != null;
  const time = useNow(600);
  const days = createMemo(async () => {
    const to = time();
    const from = midnight(to, 6);
    const list = await fetchDaily(from, to).catch(() => null);
    return { from, list: list ?? [] };
  });
  const series = createMemo((): LineSeries[] => {
    const { from, list } = days();
    const byDate = new Map(list.map((d) => [d.date, d]));
    const line = (label: string, tone: string, cop: (d: Day) => number | null | undefined): LineSeries => ({
      label,
      tone,
      points: Array.from({ length: 7 }, (_, i) => {
        const day = byDate.get(isoDate(from + i * DAY + 2 * 3600)); // past a change of clocks
        return { x: i, y: (day && cop(day)) ?? Number.NaN };
      }),
    });
    // the external pair's figures first, the heat pump's overall beside them
    const main = (d: Day) => (ext() ? d.electricity?.ext : d.electricity);
    return [
      line(t("dashboard.cop.overall"), "accent", (d) => main(d)?.cop),
      line(t("dashboard.energy.heating"), "warning", (d) => main(d)?.copByMode.heating),
      line(t("dashboard.energy.hotWater"), "success", (d) => main(d)?.copByMode.hotWater),
      ...(ext() ? [line(t("dashboard.cop.overallRocon"), "info", (d: Day) => d.electricity?.cop)] : []),
    ];
  });
  const weekday = (i: number) => {
    const start = days().from + Math.round(i) * DAY + 2 * 3600;
    return new Intl.DateTimeFormat(locale.tag(), { weekday: "short" }).format(new Date(start * 1000));
  };
  const any = () => series().some((s) => s.points.some((p) => Number.isFinite(p.y)));
  return (
    <Loading fallback={<Skeleton lines={6} />}>
      <Show when={any()} fallback={<Text tone="muted">{t("dashboard.cop.dailyEmpty")}</Text>}>
        <LineChart
          label={t("dashboard.cop.title")}
          series={series()}
          xMin={0}
          xMax={6}
          yMin={0}
          yMax={copAxisMax(series().flatMap((s) => s.points.map((p) => p.y)))}
          xFormat={weekday}
          yFormat={copFormat(locale)}
        />
      </Show>
    </Loading>
  );
}
