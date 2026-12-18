import { Card, type Column, SegmentedControl, Skeleton, Stack, Table, Text, useDevice, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { History as HistoryIcon } from "lucide";
import { Loading, Show, createMemo, createSignal } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { useNow } from "./live";
import { type CompressorRun, DAY, fetchRuns } from "./stats";

type Range = "day" | "week";
const SPAN: Record<Range, number> = { day: DAY, week: 7 * DAY };

/** The compressor's runs of the last 24 hours or 7 days, newest first, each with its heat, electricity and COP */
export function RunsCard(props: { metered: boolean }): JSX.Element {
  const [range, setRange] = createSignal<Range>("day");
  const locale = useLocale();
  const device = useDevice();
  const { params, catalog } = useCatalog();
  /** `[[heat_meter]]`: the external pair's heat and COP, the heat pump's COP beside them */
  const ext = () => catalog().heatMeter != null;
  const time = useNow(120);
  const runs = createMemo(async () => {
    const to = time();
    const list = await fetchRuns(to - SPAN[range()], to).catch(() => null);
    return (list ?? []).toReversed();
  });
  const modeLabel = (code: string | null) => {
    const variant = variantsOf(params().get("mode")).find((v) => v.code === code);
    return variant ? localized(variant.label, language()) : "–";
  };
  const kwh = (value: number | null) => (value == null ? "–" : locale.number(value, { minimumFractionDigits: 2, maximumFractionDigits: 2 }));
  const start = (run: CompressorRun) => {
    const d = new Date(run.start * 1000);
    const clock = locale.time(d.getHours() * 60 + d.getMinutes());
    if (range() === "day") return clock;
    return `${new Intl.DateTimeFormat(locale.tag(), { weekday: "short" }).format(d)} ${clock}`;
  };
  const copText = (value: number | null) => (value == null ? "–" : locale.number(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 }));
  const columns = (): Column<CompressorRun>[] => [
    { key: "start", header: t("dashboard.runs.start"), cell: start, nowrap: true },
    {
      key: "duration",
      header: t("dashboard.runs.duration"),
      cell: (r) => (r.stop == null ? t("dashboard.runs.running") : locale.timeSpan(Math.max(60, r.stop - r.start), 2)),
      nowrap: true,
    },
    { key: "mode", header: t("dashboard.runs.mode"), cell: (r) => modeLabel(r.mode), hideNarrow: true },
    { key: "defrosts", header: t("dashboard.runs.defrosts"), cell: (r) => (r.defrosts ? String(r.defrosts) : "–"), align: "end", hideNarrow: true },
    { key: "heat", header: t("dashboard.runs.heat"), cell: (r) => kwh(ext() ? r.heatExt : r.heat), align: "end" },
    ...(props.metered
      ? [
          { key: "electricity", header: t("dashboard.runs.electricity"), cell: (r: CompressorRun) => kwh(r.electricity), align: "end" as const },
          { key: "cop", header: t("dashboard.runs.cop"), cell: (r: CompressorRun) => copText(ext() ? r.copExt : r.cop), align: "end" as const },
          ...(ext()
            ? [{ key: "copRocon", header: t("dashboard.runs.copRocon"), cell: (r: CompressorRun) => copText(r.cop), align: "end" as const, hideNarrow: true }]
            : []),
        ]
      : []),
  ];
  const options = () => [
    { value: "day" as const, label: t("dashboard.cop.day") },
    { value: "week" as const, label: t("dashboard.cop.week") },
  ];
  const rangeControl = () => (
    <SegmentedControl label={t("dashboard.cop.range")} hideLabel block={device.narrow()} options={options()} value={range()} onChange={setRange} />
  );
  return (
    <Card title={t("dashboard.runs.title")} subtitle={t("dashboard.runs.subtitle")} icon={HistoryIcon} level={2} actions={device.narrow() ? undefined : rangeControl()}>
      <Stack>
        <Show when={device.narrow()}>{rangeControl()}</Show>
        <Loading fallback={<Skeleton lines={6} />}>
          <Table
            label={t("dashboard.runs.title")}
            columns={columns()}
            rows={runs()}
            rowKey={(r) => String(r.start)}
            rowTone={(r) => (r.end == null ? "accent" : undefined)}
            density="compact"
            empty={<Text tone="muted">{t("dashboard.runs.empty")}</Text>}
          />
        </Loading>
      </Stack>
    </Card>
  );
}
