import { Badge, Icon, Spinner, Text, Time as Moment, useI18n, useLocale } from "@kiesel-ui/kiesel";
import { Ban as BanIcon, CircleHelp as CircleHelpIcon, TimerOff as TimerOffIcon } from "lucide";
import type { JSX } from "@solidjs/web";
import { Match, Show, Switch } from "solid-js";
import { type CatalogParam, type Unit, localized, unitOf, variantsOf } from "../contexts/catalog";
import { t } from "../i18n";
import type { ParamValue as ParamValueType, Time, Value } from "../schema";

/** The message that writes a value with its unit */
const UNIT = {
  C: "units.celsius",
  K: "units.kelvin",
  W: "units.watt",
  Wh: "units.wattHour",
  kW: "units.kilowatt",
  kWh: "units.kilowattHour",
  "l/h": "units.litresPerHour",
  bar: "units.bar",
  h: "units.hours",
  "%": "units.percent",
  A: "units.ampere",
  min: "units.minutes",
  s: "units.seconds",
} as const satisfies Record<Unit, string>;

/** A unit's symbol in the interface language ("°C", "min") */
export function unitSymbol(unit: Unit): string {
  return t(UNIT[unit], { value: "" }).trim();
}

/**
 * A value as the gateway takes it to write: `true`, `21.5`, an enum's code,
 * `06:15`, `06:00-22:00` – undefined where there is none to start from.
 */
export function writeText(value: Value | undefined, param: CatalogParam): string | undefined {
  if (!value) return undefined;
  if ("Bool" in value) return value.Bool === null ? undefined : String(value.Bool);
  if ("I8" in value) return String(value.I8);
  if ("I16" in value) return String(value.I16);
  if ("U16" in value) return String(value.U16);
  if ("Dec" in value) return value.Dec;
  if ("Enum8" in value || "Enum16" in value) {
    const [raw, code] = "Enum8" in value ? value.Enum8 : value.Enum16;
    return code ?? variantsOf(param).find((v) => v.value === raw)?.code;
  }
  if ("Time" in value) return clock(value.Time);
  if ("TimeRange" in value) return `${clock(value.TimeRange.start)}-${clock(value.TimeRange.end)}`;
  return undefined;
}

const clock = (time: Time) => `${String(time.hour).padStart(2, "0")}:${String(time.minute).padStart(2, "0")}`;

/** A number with its unit as text, the way ValueView writes it – undefined for a value that is no number (or none) */
export function useNumberText(): (value: Value | undefined, param?: CatalogParam) => string | undefined {
  const locale = useLocale();
  return (value, param) => {
    if (value === null || value === undefined) return undefined;
    const n = "I8" in value ? value.I8 : "I16" in value ? value.I16 : "U16" in value ? value.U16 : "I32" in value ? value.I32 : "Dec" in value ? value.Dec : undefined;
    if (n === undefined || n === null) return undefined;
    const unit = unitOf(param);
    return unit ? t(UNIT[unit], { value: locale.number(n) }) : locale.number(n);
  };
}

/**
 * A value as the bus carries it, written for people: numbers in the
 * language's separators with the catalog's unit, an enum by its label,
 * a time on the clock in use. `param` is the catalog's entry for it – without
 * one a number has no unit and an enum shows the code the gateway sent.
 */
export function ValueView(props: { value: Value | undefined; param?: CatalogParam }): JSX.Element {
  const locale = useLocale();
  const i18n = useI18n();
  const withUnit = (text: string) => {
    const unit = unitOf(props.param);
    return unit ? t(UNIT[unit], { value: text }) : text;
  };
  const view = (): JSX.Element => {
    const value = props.value;
    if (value === null || value === undefined) return <Icon icon={BanIcon} tone="muted" label={t("value.none")} />;
    if ("Bool" in value) {
      if (value.Bool === null) return <Icon icon={BanIcon} tone="muted" label={t("value.none")} />;
      return (
        <Badge tone={value.Bool ? "success" : "neutral"} dot>
          {value.Bool ? t("value.on") : t("value.off")}
        </Badge>
      );
    }
    if ("I8" in value) return withUnit(locale.number(value.I8));
    if ("I16" in value) return withUnit(locale.number(value.I16));
    if ("U16" in value) return withUnit(locale.number(value.U16));
    if ("I32" in value) return withUnit(locale.number(value.I32));
    if ("Dec" in value) return withUnit(locale.number(value.Dec));
    if ("Enum8" in value || "Enum16" in value) {
      const [number, code] = "Enum8" in value ? value.Enum8 : value.Enum16;
      const variant = variantsOf(props.param).find((v) => v.value === number);
      return variant ? localized(variant.label, i18n.language()) : (code ?? String(number));
    }
    if ("Time" in value) return locale.time(clock(value.Time));
    if ("TimeRange" in value) {
      return t("value.timeRange", { start: locale.time(clock(value.TimeRange.start)), end: locale.time(clock(value.TimeRange.end)) });
    }
    return JSON.stringify(value);
  };
  return <>{view()}</>;
}

/**
 * A param's value as the gateway holds it: a spinner while a request for it
 * is on the bus ("Loading"), a timer when the device didn't answer it, a
 * question mark while nothing has asked for it yet – the gateway only knows
 * the params it queries and those other devices ask for.
 */
export function ParamValue(props: { value: ParamValueType | undefined; param?: CatalogParam }): JSX.Element {
  const known = () => (typeof props.value === "object" ? props.value : undefined);
  return (
    <Switch fallback={<Icon icon={CircleHelpIcon} tone="unknown" label={t("value.unread")} tip={t("value.unreadHint")} />}>
      <Match when={known()}>{(value) => <ValueView value={value().Value} param={props.param} />}</Match>
      <Match when={props.value === "Loading"}>
        <Spinner label={t("value.loading")} />
      </Match>
      <Match when={props.value === "NoAnswer"}>
        <Icon icon={TimerOffIcon} tone="warning" label={t("value.noAnswer")} tip={t("value.noAnswerHint")} />
      </Match>
    </Switch>
  );
}

/** How long ago the gateway got a param's value – "3 minutes ago", kept up to date; nothing before there is one */
export function ValueAge(props: { value: ParamValueType | undefined }): JSX.Element {
  const at = () => (typeof props.value === "object" ? props.value.at : undefined);
  return (
    <Show when={at()}>
      {(received) => (
        <Text tone="muted">
          <Moment value={received()} />
        </Text>
      )}
    </Show>
  );
}
