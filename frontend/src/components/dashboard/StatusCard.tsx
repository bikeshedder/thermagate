import { Callout, Card, Grid, Skeleton, Stat, Text, useLocale, useDevice } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import {
  Droplet as DropletIcon,
  Flame as FlameIcon,
  Gauge as GaugeIcon,
  Plug as PlugIcon,
  Power as PowerIcon,
  Snowflake as SnowflakeIcon,
  Sun as SunIcon,
  Zap as ZapIcon,
} from "lucide";
import { Loading, Show, createMemo } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { useLive, useNow } from "./live";
import { DAY, type Part, type Summary, fetchSummary } from "./stats";

/** Below this much electrical energy (whole kWh) a COP from the counters says too little */
const MIN_COP_KWH = 5;

/** The message naming each metered part */
const PART = {
  outdoor_unit: "dashboard.parts.outdoor_unit",
  indoor_unit: "dashboard.parts.indoor_unit",
  backup_heater: "dashboard.parts.backup_heater",
} as const satisfies Record<Part, string>;

const TONE = { Heating: "warning", HotWater: "info", Defrost: "info", Cooling: "info" } as const;
const ICON = { Heating: FlameIcon, HotWater: DropletIcon, Defrost: SnowflakeIcon, Cooling: SnowflakeIcon };

/** l/h from which the pump moves water – below it no heat output shows with the compressor off */
const MIN_FLOW = 100;

/** What the heat pump does right now: its mode and compressor, and the figures that matter */
export function StatusCard(): JSX.Element {
  const live = useLive();
  const locale = useLocale();
  const { params, catalog } = useCatalog();
  /** `[[heat_meter]]`: the external pair's heat and COPs come first, the heat pump's beside them */
  const ext = () => catalog().heatMeter != null;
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
    return since ? t("dashboard.status.compressorOnFor", { time: locale.timeSpan(Math.max(60, time() - since), 2) }) : t("dashboard.status.compressorOn");
  };

  /** A meter is configured: its values come under the device "meter" */
  const metered = () => live.entry("meter", "power") !== undefined;
  /** The pump moves water: the heat pump's heat goes on after the compressor stops (its run-on), and is lost while it stands */
  const flowing = () => (live.number("hg1", "volume_flow") ?? 0) >= MIN_FLOW;
  /** The heat output: while the compressor runs, and with the external pair whenever the pump moves water – the heat pump's own sensors sit off by an offset then */
  const heatShown = () => compressor() || (ext() && flowing());
  const copNow = () => (compressor() ? live.number("derived", ext() ? "cop_ext" : "cop") : undefined);
  /** The meter's COP – the external pair's if there is one – or without a meter the counters' with enough kWh */
  const cop = (s: Summary | null) => {
    if (metered()) {
      const e = s?.electricity;
      const value = ext() && e?.ext ? e.ext.cop : e?.cop;
      return value != null ? n(value) : "–";
    }
    return s?.cop != null && (s.counters.energy_electrical ?? 0) >= MIN_COP_KWH ? n(s.cop) : "–";
  };
  /** A moment (unix seconds) as the time of day */
  const clock = (time: number) => {
    const d = new Date(time * 1000);
    return locale.time(d.getHours() * 60 + d.getMinutes());
  };
  /** Standby draws a few watts, so W below 1 kW and kW above */
  const power = (watts: number | undefined) =>
    watts !== undefined && Math.abs(watts) < 1000
      ? t("units.watt", { value: n(watts, 0) })
      : t("units.kilowatt", { value: n(watts === undefined ? undefined : watts / 1000, 2) });
  const meteredParts = (parts: Part[], missing: Part[]) =>
    missing.length === 0
      ? t("dashboard.status.meteredAll")
      : t("dashboard.status.metered", {
          parts: new Intl.ListFormat(locale.tag(), { type: "conjunction" }).format(parts.map((p) => t(PART[p]))),
        });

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
      {/* with a meter two rows: the energy figures, then the temperatures and pressure */}
      <Grid min="120px" columns={metered() && !narrow() ? 4 : undefined} gap={4} fit stats>
        <Stat
          size={size()}
          label={t("dashboard.status.heatOutput")}
          icon={FlameIcon}
          value={heatShown() ? t("units.kilowatt", { value: n(live.number("derived", ext() ? "heat_power_ext" : "heat_power")) }) : "–"}
          delta={
            <Text tone="muted" tabular>
              {t("dashboard.status.flowSpread", {
                flow: t("units.litresPerHour", { value: n(live.number("hg1", "volume_flow"), 0) }),
                spread: t("units.kelvin", { value: n(live.number("derived", ext() ? "delta_t_ext" : "delta_t")) }),
              })}
              <Show when={ext() && compressor()}>
                {" · "}
                {t("dashboard.status.rocon", { value: t("units.kilowatt", { value: n(live.number("derived", "heat_power_phx")) }) })}
              </Show>
            </Text>
          }
        />
        <Show when={metered()}>
          <Stat
            size={size()}
            label={t("dashboard.status.powerDraw")}
            icon={PlugIcon}
            value={power(live.number("meter", "power"))}
            delta={
              <Loading fallback={<Skeleton lines={1} />}>
                <Show when={day()?.electricity}>{(e) => <Text tone="muted">{meteredParts(e().parts, e().missing)}</Text>}</Show>
              </Loading>
            }
          />
        </Show>
        <Show
          when={copNow()}
          fallback={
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
          }
        >
          {(now) => (
            <Stat
              size={size()}
              label={t("dashboard.status.copNow")}
              icon={ZapIcon}
              value={n(now())}
              delta={
                <Show
                  when={ext()}
                  fallback={
                    <Loading fallback={<Skeleton lines={1} />}>
                      <Text tone="muted">{t("dashboard.status.copDay", { value: cop(day()) })}</Text>
                    </Loading>
                  }
                >
                  <Text tone="muted">{t("dashboard.status.rocon", { value: n(live.number("derived", "cop")) })}</Text>
                </Show>
              }
            />
          )}
        </Show>
        <Show when={metered()}>
          <Stat
            size={size()}
            label={t(compressor() ? "dashboard.status.copThisRun" : "dashboard.status.copLastRun")}
            icon={ZapIcon}
            value={n(live.number("derived", ext() ? "cop_run_ext" : "cop_run"))}
            delta={
              <Text tone="muted">
                <Show when={compressor() && day()?.compressor?.runningSince}>{(since) => t("dashboard.status.runSince", { time: clock(since()) })}</Show>
                <Show when={ext()}>
                  <Show when={compressor() && day()?.compressor?.runningSince}>{" · "}</Show>
                  {t("dashboard.status.rocon", { value: n(live.number("derived", "cop_run")) })}
                </Show>
              </Text>
            }
          />
        </Show>
        <Stat
          size={size()}
          label={t("dashboard.status.outside")}
          icon={SunIcon}
          value={celsius(live.number("hg1", "outside_temp"))}
          delta={
            <Loading fallback={<Skeleton lines={1} />}>
              <Show when={day()?.outsideTemp}>{(temp) => <Text tone="muted">{t("dashboard.status.average24h", { value: celsius(temp().avg) })}</Text>}</Show>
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
