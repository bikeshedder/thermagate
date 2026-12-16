import { Callout, Card, Grid, Skeleton, Stat, Text, useLocale, useDevice } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Droplet as DropletIcon, Flame as FlameIcon, Gauge as GaugeIcon, Power as PowerIcon, Snowflake as SnowflakeIcon, Sun as SunIcon, Zap as ZapIcon } from "lucide";
import { Loading, Show, createMemo } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { useLive, useNow } from "./live";
import { DAY, type Summary, fetchSummary } from "./stats";

/** Below this much electrical energy (whole kWh) a COP from the counters says too little */
const MIN_COP_KWH = 5;

const TONE = { Heating: "warning", HotWater: "info", Defrost: "info", Cooling: "info" } as const;
const ICON = { Heating: FlameIcon, HotWater: DropletIcon, Defrost: SnowflakeIcon, Cooling: SnowflakeIcon };

/** What the heat pump does right now: its mode and compressor, and the figures that matter */
export function StatusCard(): JSX.Element {
  const live = useLive();
  const locale = useLocale();
  const { params } = useCatalog();
  const time = useNow(60);
  const device = useDevice();
  const narrow = () => device.narrow();
  const size = () => (narrow() ? "sm" : undefined);
  const day = createMemo(() => fetchSummary(time() - DAY, time()).catch(() => null));
  const week = createMemo(() => fetchSummary(time() - 7 * DAY, time()).catch(() => null));

  const mode = () => live.code("hg1", "mode");
  const modeLabel = () => {
    const variant = variantsOf(params().get("mode")).find((v) => v.code === mode());
    return variant ? localized(variant.label, language()) : t("dashboard.status.unknown");
  };
  const compressor = () => live.bool("outdoor", "status_compressor");
  const error = () => live.number("hg1", "current_error");

  const n = (value: number | undefined, digits = 1) =>
    value === undefined || Number.isNaN(value) ? "–" : locale.number(value, { minimumFractionDigits: digits, maximumFractionDigits: digits });
  const celsius = (value: number | undefined) => t("units.celsius", { value: n(value) });

  const running = () => {
    if (compressor() === undefined) return t("dashboard.status.compressorUnknown");
    if (!compressor()) return t("dashboard.status.compressorOff");
    const since = day()?.compressor?.runningSince;
    return since
      ? t("dashboard.status.compressorOnFor", { time: locale.timeSpan(Math.max(60, time() - since), 2) })
      : t("dashboard.status.compressorOn");
  };

  const cop = (s: Summary | null) => (s?.cop != null && (s.counters.energy_electrical ?? 0) >= MIN_COP_KWH ? n(s.cop) : "–");

  return (
    <Card
      tone={TONE[mode() as keyof typeof TONE] ?? "neutral"}
      icon={ICON[mode() as keyof typeof ICON] ?? PowerIcon}
      title={modeLabel()}
      subtitle={<Loading fallback={t("dashboard.status.compressorUnknown")}>{running()}</Loading>}
      level={2}
    >
      <Show when={error()}>
        {(code) => (
          <Callout tone="caution" title={t("dashboard.status.error", { code: code() })}>
            {t("dashboard.status.errorHint")}
          </Callout>
        )}
      </Show>
      <Grid min="120px" gap={4} fit stats>
        <Stat
          size={size()}
          label={t("dashboard.status.outside")}
          icon={SunIcon}
          value={celsius(live.number("hg1", "outside_temp"))}
          delta={
            <Loading fallback={<Skeleton lines={1} />}>
              <Show when={day()?.outsideTemp}>
                {(temp) => <Text tone="muted">{t("dashboard.status.average24h", { value: celsius(temp().avg) })}</Text>}
              </Show>
            </Loading>
          }
        />
        <Stat
          size={size()}
          label={t("dashboard.status.heatOutput")}
          icon={FlameIcon}
          value={compressor() ? t("units.kilowatt", { value: n(live.number("derived", "heat_power")) }) : "–"}
          delta={
            <Text tone="muted" tabular>
              {t("dashboard.status.flowSpread", {
                flow: t("units.litresPerHour", { value: n(live.number("hg1", "volume_flow"), 0) }),
                spread: t("units.kelvin", { value: n(live.number("derived", "delta_t")) }),
              })}
            </Text>
          }
        />
        <Stat
          size={size()}
          label={t("dashboard.status.cop24h")}
          icon={ZapIcon}
          value={<Loading fallback="–">{cop(day())}</Loading>}
          delta={
            <Loading fallback={<Skeleton lines={1} />}>
              <Text tone="muted">{t("dashboard.status.cop7d", { value: cop(week()) })}</Text>
            </Loading>
          }
        />
        <Stat
          size={size()}
          label={t("dashboard.status.hotWater")}
          icon={DropletIcon}
          value={celsius(live.number("hg1", "hot_water_temp_current"))}
          delta={<Text tone="muted">{t("dashboard.status.target", { value: celsius(live.number("hg1", "hot_water_temp_target")) })}</Text>}
        />
        <Stat
          size={size()}
          label={t("dashboard.status.pressure")}
          icon={GaugeIcon}
          value={t("units.bar", { value: n(live.number("hg1", "water_pressure")) })}
          delta={
            <Text tone="muted">
              {t("dashboard.status.range", {
                min: n(live.number("hg1", "water_pressure_min")),
                max: t("units.bar", { value: n(live.number("hg1", "water_pressure_max")) }),
              })}
            </Text>
          }
        />
      </Grid>
    </Card>
  );
}
