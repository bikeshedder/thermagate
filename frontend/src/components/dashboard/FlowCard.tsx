import { Card, Meter, Schematic, type SchematicPartState, Stack, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Waypoints as WaypointsIcon } from "lucide";
import { t } from "../../i18n";
import { unitSymbol } from "../ParamValue";
import { useLive } from "./live";

const W = 640;
const H = 300;

/**
 * The heat pump's water circuit: the outdoor unit heats the supply, the
 * backup heater may add to it, the 3-way valve sends it to the heating
 * circuits or the hot water tank, the pump brings the return back
 */
function drawing(): JSX.Element {
  return (
    <g fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">
      {/* the outdoor unit with its fan */}
      <g data-part="outdoor">
        <rect x="20" y="60" width="110" height="160" rx="8" fill="currentColor" fill-opacity="0.1" />
        <circle cx="75" cy="115" r="30" stroke-width="2" />
        <path d="M75 115 L75 90 M75 115 L97 128 M75 115 L53 128" stroke-width="2" />
        <path d="M40 175 H110 M40 192 H110" stroke-width="2" />
      </g>
      {/* the supply: through the backup heater to the valve */}
      <path d="M130 90 H210 M262 90 H330" />
      <g data-part="heater" stroke-width="2">
        <rect x="210" y="72" width="52" height="36" rx="5" fill="currentColor" fill-opacity="0.1" />
        <path d="M218 90 L226 80 L234 100 L242 80 L250 100 L256 90" />
      </g>
      {/* the 3-way valve */}
      <g data-part="valve" fill="currentColor" fill-opacity="0.15" stroke-width="2">
        <path d="M330 80 L346 90 L330 100 Z" />
        <path d="M362 80 L346 90 L362 100 Z" />
        <path d="M336 106 L346 90 L356 106 Z" />
      </g>
      {/* up the heating circuits */}
      <path d="M362 90 H500" />
      <g data-part="circuits">
        <rect x="500" y="40" width="110" height="90" rx="6" fill="currentColor" fill-opacity="0.1" />
        <path d="M520 52 V118 M540 52 V118 M560 52 V118 M580 52 V118" stroke-width="2" />
      </g>
      {/* down the coil of the hot water tank */}
      <path d="M346 106 V180 H470 L500 190 L470 200 L500 210 L470 220 H440 V260" />
      <g data-part="tank">
        <rect x="450" y="160" width="160" height="90" rx="18" />
      </g>
      {/* the return: from the circuits past the pump into the outdoor unit */}
      <path d="M610 130 V150 H630 V260 H180 V200 H130" />
      <g data-part="pump" stroke-width="2.5">
        <circle cx="260" cy="260" r="16" fill="currentColor" fill-opacity="0.12" />
        <path d="M252 250 V270 L270 260 Z" fill="currentColor" fill-opacity="0.35" />
      </g>
    </g>
  );
}

/** The supply meter's scale: as the hot water tank's */
const MAX_SUPPLY = 70;

/** Where the heat goes: the circuit with its temperatures, flow and what runs, and the heat pump's supply against its target */
export function FlowCard(): JSX.Element {
  const live = useLive();
  const locale = useLocale();
  const celsius = (value: number | undefined) =>
    t("units.celsius", { value: value === undefined ? "–" : locale.number(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) });
  const supply = () => live.number("hg1", "feed_temperature_current");
  const target = () => live.number("hg1", "feed_temperature_target");
  const on = (v: boolean | undefined): SchematicPartState => (v ? "active" : "idle");
  const mode = () => live.code("hg1", "mode");
  const flow = () => live.number("hg1", "volume_flow");
  const valve = () => live.number("hg1", "mix_3uvdhw");
  const loading = (device: string, param: string) => live.value(device, param) === undefined;
  const value = (device: string, param: string) => live.number(device, param) ?? null;

  return (
    <Card title={t("dashboard.flow.title")} icon={WaypointsIcon} level={2}>
      <Stack gap={4}>
        <Schematic label={t("dashboard.flow.title")} width={W} height={H} drawing={drawing()}>
          <Schematic.Value
            x={75}
            y={56}
            placement="top"
            label={t("dashboard.flow.outside")}
            value={value("hg1", "outside_temp")}
            digits={1}
            unit={unitSymbol("C")}
            loading={loading("hg1", "outside_temp")}
          />
          <Schematic.Value
            x={188}
            y={94}
            placement="bottom"
            label={t("dashboard.flow.heatPump")}
            value={value("hg1", "feed_temp_phx")}
            digits={1}
            unit={unitSymbol("C")}
            loading={loading("hg1", "feed_temp_phx")}
          />
          <Schematic.Value
            x={296}
            y={86}
            placement="top"
            label={t("dashboard.flow.supply")}
            value={value("hg1", "feed_temperature_current")}
            digits={1}
            unit={unitSymbol("C")}
            loading={loading("hg1", "feed_temperature_current")}
          />
          <Schematic.Value
            x={352}
            y={135}
            placement="end"
            label={t("dashboard.flow.valve")}
            value={valve() ?? null}
            unit={unitSymbol("%")}
            loading={loading("hg1", "mix_3uvdhw")}
          />
          <Schematic.Value
            x={555}
            y={36}
            placement="top"
            label={t("dashboard.flow.target")}
            value={value("hg1", "feed_temperature_target")}
            digits={1}
            unit={unitSymbol("C")}
            loading={loading("hg1", "feed_temperature_target")}
          />
          <Schematic.Value
            x={530}
            y={205}
            label={t("dashboard.flow.hotWater")}
            value={value("hg1", "hot_water_temp_current")}
            digits={1}
            unit={unitSymbol("C")}
            loading={loading("hg1", "hot_water_temp_current")}
          />
          <Schematic.Value
            x={400}
            y={260}
            label={t("dashboard.flow.return")}
            value={value("hg1", "return_flow_temp")}
            digits={1}
            unit={unitSymbol("C")}
            loading={loading("hg1", "return_flow_temp")}
          />
          <Schematic.Value
            x={260}
            y={278}
            placement="bottom"
            label={t("dashboard.flow.flow")}
            value={flow() ?? null}
            unit={unitSymbol("l/h")}
            loading={loading("hg1", "volume_flow")}
          />
          <Schematic.Part
            target="outdoor"
            label={t("dashboard.flow.outdoorUnit")}
            state={live.number("hg1", "current_error") ? "fault" : on(live.bool("outdoor", "status_compressor"))}
          />
          <Schematic.Part target="heater" label={t("dashboard.flow.backupHeater")} state={on((live.number("hg1", "buh_current_output") ?? 0) > 0)} />
          <Schematic.Part target="valve" label={t("dashboard.flow.valve")} state={on((valve() ?? 0) > 0)} />
          <Schematic.Part target="circuits" label={t("dashboard.flow.circuits")} state={on(mode() === "Heating" || mode() === "Cooling")} />
          <Schematic.Part target="tank" label={t("dashboard.flow.tank")} state={on(mode() === "HotWater")} />
          <Schematic.Part target="pump" label={t("dashboard.flow.pump")} state={on((flow() ?? 0) > 0)} />
        </Schematic>
        <Meter
          size="lg"
          label={t("dashboard.flow.heatPumpSupply")}
          value={supply() ?? 0}
          max={MAX_SUPPLY}
          valueText={celsius(supply())}
          target={target()}
          targetText={t("dashboard.flow.targetValue", { value: celsius(target()) })}
          showTarget
          tone="warning"
        />
      </Stack>
    </Card>
  );
}
