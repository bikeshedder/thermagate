import { Card, Cluster, type Column, Icon, SegmentedControl, Skeleton, Stack, Switch, Table, Text, useDevice, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { History as HistoryIcon } from "lucide";
import { Loading, Show, createMemo, createSignal } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { variantIcon } from "../enumOptions";
import { useNow } from "./live";
import { DAY, type Run, clock, fetchCycles } from "./stats";

type Range = "day" | "week";
const SPAN: Record<Range, number> = { day: DAY, week: 7 * DAY };

/**
 * The compressor's cycles of the last 24 hours or 7 days, newest first, each with its heat, electricity and COP –
 * defrosts included, or each defrost a row of its own
 */
export function CyclesCard(props: { metered: boolean }): JSX.Element {
  const [range, setRange] = createSignal<Range>("day");
  const [separate, setSeparate] = createSignal(false);
  const locale = useLocale();
  const device = useDevice();
  const { params, catalog } = useCatalog();
  /** `[[heat_meter]]`: the external pair's heat and COP, the heat pump's COP beside them */
  const ext = () => catalog().heatMeter != null;
  const time = useNow(120);
  const cycles = createMemo(async () => {
    const to = time();
    const list = await fetchCycles(to - SPAN[range()], to).catch(() => null);
    return (list ?? []).toReversed();
  });
  const rows = (): Run[] => (separate() ? cycles().flatMap((c) => c.runs.toReversed()) : cycles());
  const isDefrost = (r: Run) => r.mode === "Defrost";
  /** The mode with its icon */
  const modeCell = (code: string | null) => {
    const variant = variantsOf(params().get("mode")).find((v) => v.code === code);
    if (!variant) return "–";
    const icon = variantIcon(variant);
    return (
      <Cluster gap={2} align="center" nowrap>
        {icon && <Icon icon={icon} tone="muted" />}
        {localized(variant.label, language())}
      </Cluster>
    );
  };
  const kwh = (value: number | null) => (value == null ? "–" : locale.number(value, { minimumFractionDigits: 2, maximumFractionDigits: 2 }));
  /** A moment of a cycle: the time, over 7 days with the weekday */
  const moment = (seconds: number) => {
    const d = new Date(seconds * 1000);
    const hm = locale.time(d.getHours() * 60 + d.getMinutes());
    if (range() === "day") return hm;
    return `${new Intl.DateTimeFormat(locale.tag(), { weekday: "short" }).format(d)} ${hm}`;
  };
  /** A defrost's COP says nothing: it takes heat from the water */
  const copText = (r: Run, value: number | null) =>
    value == null || isDefrost(r) ? "–" : locale.number(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
  const columns = (): Column<Run>[] => [
    { key: "start", header: t("dashboard.cycles.start"), cell: (r) => <Text mono>{moment(r.start)}</Text>, nowrap: true },
    // when the compressor stopped: the duration's end, the run-on not counted
    { key: "end", header: t("dashboard.cycles.end"), cell: (r) => (r.stop == null ? "–" : <Text mono>{moment(r.stop)}</Text>), nowrap: true },
    {
      key: "duration",
      header: t("dashboard.cycles.duration"),
      cell: (r) => (r.stop == null ? t("dashboard.cycles.running") : <Text mono>{clock(r.stop - r.start)}</Text>),
      align: "end",
      nowrap: true,
    },
    {
      key: "mode",
      header: t("dashboard.cycles.mode"),
      cell: (r) => modeCell(r.mode),
      // which row is a defrost
      hideNarrow: !separate(),
    },
    ...(separate()
      ? []
      : [
          {
            key: "defrosts",
            header: t("dashboard.cycles.defrosts"),
            cell: (r: Run) => (r.defrosts ? String(r.defrosts) : "–"),
            align: "end" as const,
            hideNarrow: true,
          },
        ]),
    {
      key: "heat",
      header: t("dashboard.cycles.heat"),
      unit: "kWh",
      cell: (r) => kwh(ext() ? r.heatExt : r.heat),
      align: "end",
    },
    ...(props.metered
      ? [
          {
            key: "electricity",
            header: t("dashboard.cycles.electricity"),
            unit: "kWh",
            cell: (r: Run) => kwh(r.electricity),
            align: "end" as const,
          },
          {
            key: "cop",
            header: t("dashboard.cycles.cop"),
            cell: (r: Run) => copText(r, ext() ? r.copExt : r.cop),
            align: "end" as const,
          },
          ...(ext()
            ? [
                {
                  key: "copRocon",
                  header: t("dashboard.cycles.copRocon"),
                  cell: (r: Run) => copText(r, r.cop),
                  align: "end" as const,
                  hideNarrow: true,
                },
              ]
            : []),
        ]
      : []),
  ];
  const options = () => [
    { value: "day" as const, label: t("dashboard.cop.day") },
    { value: "week" as const, label: t("dashboard.cop.week") },
  ];
  const separateSwitch = () => <Switch label={t("dashboard.cycles.separate")} checked={separate()} onChange={setSeparate} />;
  const rangeControl = () => (
    <SegmentedControl label={t("dashboard.cop.range")} hideLabel block={device.narrow()} options={options()} value={range()} onChange={setRange} />
  );
  return (
    <Card
      title={t("dashboard.cycles.title")}
      subtitle={t("dashboard.cycles.subtitle")}
      icon={HistoryIcon}
      level={2}
      actions={
        device.narrow() ? undefined : (
          <Cluster gap={4} align="center">
            {separateSwitch()}
            {rangeControl()}
          </Cluster>
        )
      }
    >
      <Stack>
        <Show when={device.narrow()}>
          {separateSwitch()}
          {rangeControl()}
        </Show>
        <Loading fallback={<Skeleton lines={6} />}>
          <Table
            label={t("dashboard.cycles.title")}
            columns={columns()}
            rows={rows()}
            rowKey={(r) => String(r.start)}
            rowTone={(r) => (r.end == null ? "accent" : undefined)}
            density="compact"
            empty={<Text tone="muted">{t("dashboard.cycles.empty")}</Text>}
          />
        </Loading>
      </Stack>
    </Card>
  );
}
