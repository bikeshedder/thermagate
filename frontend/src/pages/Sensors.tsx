import {
  Button,
  Callout,
  Card,
  Cluster,
  CodeBlock,
  DescriptionList,
  type Column,
  Grid,
  ObjectHeader,
  PageContent,
  SegmentedControl,
  Select,
  Skeleton,
  Stack,
  Table,
  Tag,
  Text,
  TimeChart,
  useDevice,
  useLocale,
} from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Crosshair as CrosshairIcon, WandSparkles as WandIcon, ChartLine as ChartLineIcon, Moon as MoonIcon, Thermometer as ThermometerIcon } from "lucide";
import { Loading, Show, createMemo, createSignal } from "solid-js";
import { useLive, useNow } from "../components/dashboard/live";
import { DAY, type StandbyPeriod, align, fetchSeries, fetchStandby, fetchSummary, lowest } from "../components/dashboard/stats";
import { type Calibration, calibrate, closestToMean, suggestedOffset } from "../components/sensors/calibration";
import { type SensorInfo, useCatalog } from "../contexts/catalog";
import { t } from "../i18n";

/** The external sensors: their values, the pair against the heat pump's sensors, calibration and the standby check */
export function Sensors() {
  const { catalog } = useCatalog();
  return (
    <>
      <ObjectHeader icon={ThermometerIcon} title={t("sensors.title")} description={t("sensors.description")} />
      <PageContent>
        <Show when={catalog().sensors.length > 0} fallback={<Callout tone="note">{t("sensors.none")}</Callout>}>
          <Stack gap={5}>
            <LiveCard />
            <Show when={catalog().heatMeter}>
              <DeltaCard />
            </Show>
            <Grid columns={useDevice().narrow() ? 1 : [1, 1]} gap={5}>
              <CalibrationCard />
              <StandbyCard />
            </Grid>
          </Stack>
        </Show>
      </PageContent>
    </>
  );
}

/** A sensor's name, its id without one */
const nameOf = (sensor: SensorInfo) => sensor.name ?? sensor.id;

/** Every sensor's live value, offset and part in the pair */
function LiveCard(): JSX.Element {
  const { catalog } = useCatalog();
  const live = useLive();
  const locale = useLocale();
  const kelvin = (v: number) =>
    t("units.kelvin", { value: locale.number(v, { minimumFractionDigits: 2, maximumFractionDigits: 3, signDisplay: "exceptZero" }) });
  const role = (id: string) => {
    const pair = catalog().heatMeter;
    if (pair?.feed === id) return <Tag tone="warning">{t("sensors.feed")}</Tag>;
    if (pair?.return === id) return <Tag tone="info">{t("sensors.return")}</Tag>;
    return null;
  };
  const columns = (): Column<SensorInfo>[] => [
    { key: "name", header: t("sensors.name"), cell: (s) => nameOf(s) },
    { key: "id", header: t("sensors.id"), cell: (s) => <Text tone="muted">{s.id}</Text>, hideNarrow: true },
    {
      key: "value",
      header: t("sensors.value"),
      cell: (s) => {
        const value = live.number("sensor", s.id);
        return value === undefined ? "–" : t("units.celsius", { value: locale.number(value, { minimumFractionDigits: 2, maximumFractionDigits: 2 }) });
      },
      align: "end",
      nowrap: true,
    },
    { key: "offset", header: t("sensors.offset"), cell: (s) => (s.offset ? kelvin(s.offset) : "–"), align: "end", hideNarrow: true },
    { key: "role", header: t("sensors.pair"), cell: (s) => role(s.id), hideNarrow: true },
  ];
  return (
    <Card title={t("sensors.live")} icon={ThermometerIcon} level={2}>
      <Table label={t("sensors.live")} columns={columns()} rows={catalog().sensors} rowKey={(s) => s.id} density="compact" />
    </Card>
  );
}

/** The pair's delta T against the heat pump's t-V − t-R over the last day: where they part, one is off */
function DeltaCard(): JSX.Element {
  const locale = useLocale();
  const time = useNow(300);
  const data = createMemo(async () => {
    const to = time();
    const from = to - DAY;
    // the labels before the await: read after it, they wouldn't follow the language
    const labels = [t("sensors.ownPair"), t("sensors.rocon")];
    const [own, rocon] = await Promise.all([
      fetchSeries("derived", ["delta_t_ext"], from, to).catch(() => null),
      fetchSeries("hg1", ["feed_temp_phx", "return_flow_temp"], from, to).catch(() => null),
    ]);
    const ext = own?.find((s) => s.param === "delta_t_ext");
    const feed = rocon?.find((s) => s.param === "feed_temp_phx");
    const ret = rocon?.find((s) => s.param === "return_flow_temp");
    if (!feed?.points.length || !ret?.points.length) return null;
    // the heat pump's t-V − t-R per bucket, as a series of its own
    const returns = new Map(ret.points.map((p) => [p[0], p[1]]));
    const roconDelta = {
      ...feed,
      param: "rocon",
      points: feed.points.flatMap((p) => {
        const r = returns.get(p[0]);
        return r === undefined ? [] : [[p[0], p[1] - r, p[1] - r, p[1] - r] as [number, number, number, number]];
      }),
    };
    // the own pair only where it was recorded: NaN elsewhere, so its line starts there
    const pair = ext?.points.length ? ext : { ...roconDelta, param: "delta_t_ext", points: [] };
    const { times, values } = align([pair, roconDelta]);
    return {
      times: times.map((s) => s * 1000),
      series: [
        { label: labels[0], values: values[0], tone: "accent" },
        { label: labels[1], values: values[1], tone: "warning" },
      ],
    };
  });
  const kelvin = (v: number) => t("units.kelvin", { value: locale.number(v, { maximumFractionDigits: 1 }) });
  const timeFormat = (ms: number) => {
    const d = new Date(ms);
    return locale.time(d.getHours() * 60 + d.getMinutes());
  };
  return (
    <Card title={t("sensors.delta")} subtitle={t("sensors.deltaHint")} icon={ChartLineIcon} level={2}>
      <Loading fallback={<Skeleton lines={6} />}>
        <Show when={data()} fallback={<Text tone="muted">{t("sensors.deltaEmpty")}</Text>}>
          {(d) => (
            <TimeChart
              label={t("sensors.delta")}
              kind="line"
              times={d().times}
              series={d().series}
              min={Math.floor(lowest(d().series.flatMap((s) => s.values)))}
              format={kelvin}
              timeFormat={timeFormat}
              height="220px"
            />
          )}
        </Show>
      </Loading>
    </Card>
  );
}

type Window = "10" | "30" | "60";

/** One sensor against the reference, on the same pipe or in the same water bath */
type Row = { sensor: SensorInfo; calibration: Calibration | null };

/** All sensors in one place against a reference: each one's mean difference and the offset that evens it out */
function CalibrationCard(): JSX.Element {
  const { catalog } = useCatalog();
  const locale = useLocale();
  const sensors = () => catalog().sensors;
  const [chosen, setReference] = createSignal<string>();
  const reference = () => chosen() ?? catalog().heatMeter?.feed ?? sensors()[0]?.id ?? "";
  const [window, setWindow] = createSignal<Window>("10");
  const time = useNow(30);
  const series = createMemo(async () => {
    const to = time();
    const ids = sensors().map((s) => s.id);
    if (!ids.length) return [];
    return (await fetchSeries("sensor", ids, to - Number(window()) * 60, to).catch(() => null)) ?? [];
  });
  const rows = createMemo((): Row[] => {
    const ref = series().find((s) => s.param === reference());
    return sensors()
      .filter((s) => s.id !== reference())
      .map((sensor) => {
        const own = series().find((s) => s.param === sensor.id);
        return { sensor, calibration: ref && own ? calibrate(ref, own) : null };
      });
  });
  const pick = () => {
    const id = closestToMean(series());
    if (id) setReference(id);
  };
  const options = () => sensors().map((s) => ({ value: s.id, label: nameOf(s) }));
  const k = (v: number, sign = true) =>
    t("units.kelvin", { value: locale.number(v, { minimumFractionDigits: 3, maximumFractionDigits: 3, signDisplay: sign ? "exceptZero" : "auto" }) });
  const calibrated = () => rows().filter((r): r is Row & { calibration: Calibration } => r.calibration !== null);
  const columns = (): Column<Row>[] => [
    { key: "name", header: t("sensors.name"), cell: (r) => nameOf(r.sensor) },
    // how much higher it reads than the reference
    { key: "difference", header: t("sensors.difference"), cell: (r) => (r.calibration ? k(-r.calibration.mean) : "–"), align: "end", nowrap: true },
    {
      key: "spread",
      header: t("sensors.spread"),
      cell: (r) => (r.calibration ? k(r.calibration.spread, false) : "–"),
      align: "end",
      nowrap: true,
      hideNarrow: true,
    },
    {
      key: "compared",
      header: t("sensors.compared"),
      cell: (r) => (r.calibration ? t("sensors.minutes", { count: r.calibration.minutes }) : "–"),
      align: "end",
      nowrap: true,
      hideNarrow: true,
    },
    { key: "offset", header: t("sensors.offset"), cell: (r) => (r.sensor.offset ? k(r.sensor.offset) : "–"), align: "end", nowrap: true, hideNarrow: true },
    {
      key: "newOffset",
      header: t("sensors.newOffset"),
      cell: (r) => (r.calibration ? k(suggestedOffset(r.calibration, r.sensor.offset)) : "–"),
      align: "end",
      nowrap: true,
    },
  ];
  const toml = () =>
    calibrated()
      .map((r) => `[[sensor]]\nid = "${r.sensor.id}"\noffset = ${suggestedOffset(r.calibration, r.sensor.offset)}`)
      .join("\n\n");
  return (
    <Card title={t("sensors.calibration")} icon={CrosshairIcon} level={2}>
      <Stack>
        <Text tone="muted">{t("sensors.calibrationHint")}</Text>
        <Cluster align="end">
          <Stack grow>
            <Select label={t("sensors.reference")} options={options()} value={reference()} onChange={setReference} block />
          </Stack>
          <Button icon={WandIcon} disabled={series().length < 2} onClick={pick}>
            {t("sensors.pickReference")}
          </Button>
        </Cluster>
        <SegmentedControl
          label={t("sensors.window")}
          options={[
            { value: "10" as const, label: t("sensors.minutesShort", { count: 10 }) },
            { value: "30" as const, label: t("sensors.minutesShort", { count: 30 }) },
            { value: "60" as const, label: t("sensors.minutesShort", { count: 60 }) },
          ]}
          value={window()}
          onChange={setWindow}
          block
        />
        <Loading fallback={<Skeleton lines={4} />}>
          <Show when={calibrated().length > 0} fallback={<Text tone="muted">{t("sensors.calibrationEmpty")}</Text>}>
            <Stack>
              <Table label={t("sensors.calibration")} columns={columns()} rows={rows()} rowKey={(r) => r.sensor.id} density="compact" />
              <Show when={calibrated().some((r) => r.calibration.spread > 0.1)}>
                <Callout tone="warning">{t("sensors.unsteady")}</Callout>
              </Show>
              <CodeBlock language="toml" title={t("sensors.newOffsets")} code={toml()} />
            </Stack>
          </Show>
        </Loading>
      </Stack>
    </Card>
  );
}

/**
 * The last week's standby periods: with nothing heating, delta T is the
 * sensors' offset plus what the water loses outdoors. With a calibrated pair
 * that loss is what is left, worked out per period and over the week.
 */
function StandbyCard(): JSX.Element {
  const locale = useLocale();
  const { catalog } = useCatalog();
  const metered = () => catalog().heatMeter != null;
  const time = useNow(600);
  const periods = createMemo(async () => {
    const to = time();
    return ((await fetchStandby(to - 7 * DAY, to).catch(() => null)) ?? []).toReversed();
  });
  /** kWh lost outside the runs over the 7 days: every such stretch, not only the steady periods */
  const lost = createMemo(async () => {
    const to = time();
    return (await fetchSummary(to - 7 * DAY, to).catch(() => null))?.standbyLoss ?? null;
  });
  const watts = (kw: number | null) => (kw == null ? "–" : t("units.watt", { value: locale.number(kw * 1000, { maximumFractionDigits: 0 }) }));
  const kwh = (v: number) => t("units.kilowattHour", { value: locale.number(v, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) });
  const k = (v: number | null) =>
    v == null ? "–" : t("units.kelvin", { value: locale.number(v, { minimumFractionDigits: 2, maximumFractionDigits: 2, signDisplay: "exceptZero" }) });
  const when = (p: StandbyPeriod) => {
    const d = new Date(p.from * 1000);
    return `${new Intl.DateTimeFormat(locale.tag(), { weekday: "short" }).format(d)} ${locale.time(d.getHours() * 60 + d.getMinutes())}`;
  };
  /** The mean of a column over all periods, weighted by their length */
  const mean = (pick: (p: StandbyPeriod) => number | null) => {
    let [sum, weight] = [0, 0];
    for (const p of periods()) {
      const v = pick(p);
      if (v != null) [sum, weight] = [sum + v * (p.to - p.from), weight + (p.to - p.from)];
    }
    return weight ? sum / weight : null;
  };
  const columns = (): Column<StandbyPeriod>[] => [
    { key: "from", header: t("sensors.from"), cell: when, nowrap: true },
    { key: "duration", header: t("sensors.duration"), cell: (p) => locale.timeSpan(p.to - p.from, 2), nowrap: true, hideNarrow: true },
    { key: "flow", header: t("sensors.flow"), cell: (p) => locale.number(p.flow, { maximumFractionDigits: 0 }), align: "end", hideNarrow: true },
    { key: "rocon", header: t("sensors.rocon"), cell: (p) => k(p.deltaT), align: "end", nowrap: true },
    { key: "own", header: t("sensors.ownPair"), cell: (p) => k(p.deltaTExt), align: "end", nowrap: true },
    ...(metered() ? [{ key: "loss", header: t("sensors.loss"), cell: (p: StandbyPeriod) => watts(p.lossExt), align: "end" as const, nowrap: true }] : []),
  ];
  return (
    <Card title={t("sensors.standby")} icon={MoonIcon} level={2}>
      <Stack>
        <Text tone="muted">{t("sensors.standbyHint")}</Text>
        <Loading fallback={<Skeleton lines={5} />}>
          <Show when={periods().length > 0} fallback={<Text tone="muted">{t("sensors.standbyEmpty")}</Text>}>
            <DescriptionList
              items={[
                { label: t("sensors.meanRocon"), value: k(mean((p) => p.deltaT)) },
                { label: t("sensors.meanOwn"), value: k(mean((p) => p.deltaTExt)) },
                ...(metered() ? [{ label: t("sensors.meanLoss"), value: watts(mean((p) => p.lossExt)) }] : []),
                ...(metered() && lost() != null
                  ? [{ label: t("sensors.lostWeek"), value: t("sensors.lostValue", { total: kwh(lost()!), perDay: kwh(lost()! / 7) }) }]
                  : []),
              ]}
            />
            <Table label={t("sensors.standby")} columns={columns()} rows={periods()} rowKey={(p) => String(p.from)} density="compact" />
          </Show>
        </Loading>
      </Stack>
    </Card>
  );
}
