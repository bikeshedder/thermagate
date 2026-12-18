import { Card, DescriptionList, Meter, Stat, Stack, useDevice, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Heater as HeaterIcon, Home as HomeIcon } from "lucide";
import { Show, createEffect } from "solid-js";
import { useSocket } from "../../contexts/socket";
import { t } from "../../i18n";
import { useLive } from "./live";

/** The meter's scale until the circuit's max. supply is known */
const DEFAULT_MAX = 60;

/** What a room sensor that isn't connected reads */
const NOT_CONNECTED = -40;

/** Settings of a circuit the card shows: read when it opens (the values are read all the time) */
const SETTINGS = ["weather_compensated", "heating_curve", "max_feed_temp"];

/**
 * One heating circuit: its supply against the target, the room, and how it is set.
 * Circuit 1 is the heat pump's own (its supply is the heat pump's), 2 and up
 * are mixer modules (the supply comes from the mixer, HCM n)
 */
export function CircuitCard(props: { number: number }): JSX.Element {
  const live = useLive();
  const locale = useLocale();
  const device = useDevice();
  const size = () => (device.narrow() ? "sm" : undefined);
  const { socket, connected } = useSocket();
  const hc = () => `hc${props.number}`;
  createEffect(
    () => connected(),
    (on) => {
      if (on) socket.emit("read", { params: SETTINGS.map((param) => ({ device: hc(), param })) });
    },
  );

  const supply = () => (props.number === 1 ? live.number("hg1", "feed_temperature_current") : live.number(`hcm${props.number}`, "feed_temp_hc_current"));
  const target = () => live.number(hc(), "feed_temp_hc_target");
  /** How the supply target is set: by the heating curve or fixed */
  const control = () => live.code(hc(), "weather_compensated");
  const fixed = () => control() === "FeedTempFixed";
  const controlLabel = () => {
    if (fixed()) return t("dashboard.circuit.fixed");
    if (control() === "WeatherCompensated") return t("dashboard.circuit.weather");
    return "–";
  };

  const room = () => {
    const value = live.number(hc(), "room_temp");
    return value === undefined || value <= NOT_CONNECTED ? undefined : value;
  };

  const n = (value: number | undefined, digits = 1) =>
    value === undefined ? "–" : locale.number(value, { minimumFractionDigits: digits, maximumFractionDigits: digits });
  const celsius = (value: number | undefined) => t("units.celsius", { value: n(value) });
  // the targets go in half degrees: 21 and 21.5, side by side
  const short = (value: number | undefined) => (value === undefined ? "–" : locale.number(value, { maximumFractionDigits: 1 }));

  const items = () => [
    { label: t("dashboard.circuit.control"), value: controlLabel() },
    // the curve does nothing while the supply is fixed
    ...(fixed() ? [] : [{ label: t("dashboard.circuit.curve"), value: n(live.number(hc(), "heating_curve"), 2) }]),
    { label: t("dashboard.circuit.maxSupply"), value: celsius(live.number(hc(), "max_feed_temp")) },
    {
      label: t("dashboard.circuit.roomTargets"),
      value: t("dashboard.circuit.targets", {
        one: short(live.number(hc(), "room_temp_target_1")),
        two: short(live.number(hc(), "room_temp_target_2")),
        three: t("units.celsius", { value: short(live.number(hc(), "room_temp_target_3")) }),
      }),
    },
    { label: t("dashboard.circuit.reduced"), value: celsius(live.number(hc(), "reduce_room_temp")) },
  ];

  return (
    <Card title={t("dashboard.circuit.title", { n: props.number })} icon={HeaterIcon} level={2}>
      <Stack gap={4}>
        <Meter
          size="lg"
          label={t("dashboard.circuit.supply")}
          value={supply() ?? 0}
          max={live.number(hc(), "max_feed_temp") ?? DEFAULT_MAX}
          valueText={celsius(supply())}
          target={target()}
          targetText={t(fixed() ? "dashboard.circuit.targetFixed" : "dashboard.circuit.target", { value: celsius(target()) })}
          showTarget
          tone="warning"
        />
        <Show when={room() !== undefined}>
          <Stat size={size()} label={t("dashboard.circuit.room")} icon={HomeIcon} value={celsius(room())} />
        </Show>
        <DescriptionList items={items()} />
      </Stack>
    </Card>
  );
}
