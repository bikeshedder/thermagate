import { Dial, NumberField, RadioGroup, Select, Stack, Switch, TimeField, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Match, Show, Switch as Branch } from "solid-js";
import { type CatalogParam, unitOf, variantsOf } from "../contexts/catalog";
import { t } from "../i18n";
import type { Value } from "../schema";
import { variantOption } from "./enumOptions";
import { unitSymbol, writeText } from "./ParamValue";

type Kind = "bool" | "integer" | "decimal" | "enum" | "time" | "timeRange";

function kindOf(param: CatalogParam): Kind {
  const type = param.type;
  if ("Bool" in type) return "bool";
  if ("Dec" in type) return "decimal";
  if ("Enum8" in type || "Enum16" in type) return "enum";
  if ("Time" in type) return "time";
  if ("TimeRange" in type) return "timeRange";
  return "integer";
}

/** The decimal places of a step: 1 → 0, 0.5 → 1, 0.25 → 2 */
function decimalsOf(step: number): number {
  const [, fraction = ""] = String(step).split(".");
  return fraction.length;
}

/** min, max, step and factory setting of a number param, as numbers */
function numberLimits(param: CatalogParam): { min?: number; max?: number; step?: number; decimals?: number; factory?: number } {
  const type = param.type;
  const num = (v: string | number | null | undefined) => (v === null || v === undefined ? undefined : Number(v));
  if ("Dec" in type) {
    const dec = type.Dec;
    // the catalog's increment is in the shown unit (1, 0.5, 0.1): as many
    // decimals as it has – a scale of 10 with an increment of 1 has none
    const step = num(dec.step) ?? 10 ** -dec.scale;
    return { min: num(dec.min), max: num(dec.max), step, decimals: Math.min(dec.scale, decimalsOf(step)), factory: num(dec.default) };
  }
  const int = "I8" in type ? type.I8 : "I16" in type ? type.I16 : "U16" in type ? type.U16 : undefined;
  return { min: num(int?.min), max: num(int?.max), step: num(int?.step) ?? 1, decimals: 0, factory: num(int?.default) };
}

/**
 * The text a param's field starts from: its current value as the gateway
 * writes it – a time range that isn't set is off ("")
 */
export function startText(param: CatalogParam, value: Value | undefined): string | undefined {
  return writeText(value, param) ?? (kindOf(param) === "timeRange" ? "" : undefined);
}

/**
 * The field for a param's new value, as its type needs it – a switch, a
 * gauge for a number with a known range (a field where it's open), a select, a time, a switching time. Its
 * text is what the gateway writes ("21.5", "Heating", "06:00-22:00", "" off).
 */
export function WriteField(props: {
  param: CatalogParam;
  /** The value now – a switching time switched on starts from it */
  value: Value | undefined;
  text: string | undefined;
  onText: (text: string | undefined) => void;
}): JSX.Element {
  const kind = () => kindOf(props.param);
  const limits = () => numberLimits(props.param);
  const locale = useLocale();
  /** The number as the gauge shows it, with the param's decimals – the unit is set beside it */
  const decimal = (v: number) => {
    const d = limits().decimals ?? 0;
    return locale.number(v, { minimumFractionDigits: d, maximumFractionDigits: d });
  };
  /** A number within known limits: a gauge from min to max, filled from 0 where the range runs through it */
  const ranged = () => limits().min !== undefined && limits().max !== undefined && limits().max! > limits().min!;
  const origin = () => {
    const { min = 0, max = 0 } = limits();
    return min < 0 && max > 0 ? 0 : undefined;
  };
  const setNumber = (v: number | undefined) => setText(v === undefined ? undefined : v.toFixed(limits().decimals ?? 0));
  const text = () => props.text;
  const setText = (v: string | undefined) => props.onText(v);
  const unit = () => {
    const u = unitOf(props.param);
    return u ? unitSymbol(u) : undefined;
  };
  const range = () => {
    const [start, end] = (text() ?? "").split("-");
    return { start: start?.trim() || undefined, end: end?.trim() || undefined };
  };
  const options = () => variantsOf(props.param).map(variantOption);
  /** Variants with a description read better as a list than in a select */
  const described = () => options().some((o) => o.description);
  const setRange = (start: string | undefined, end: string | undefined) => setText(start && end ? `${start}-${end}` : undefined);

  return (
    <Branch>
      <Match when={kind() === "bool"}>
        <Switch label={t("value.on")} checked={text() === "true"} onChange={(on) => setText(String(on))} />
      </Match>
      <Match when={(kind() === "integer" || kind() === "decimal") && ranged()}>
        <Stack align="center">
          <Dial
            variant="gauge"
            size="xl"
            steppers
            label={t("write.value")}
            value={text() === undefined ? undefined : Number(text())}
            onChange={setNumber}
            min={limits().min}
            max={limits().max}
            step={limits().step}
            origin={origin()}
            defaultValue={limits().factory}
            unit={unit()}
            format={decimal}
          />
        </Stack>
      </Match>
      <Match when={kind() === "integer" || kind() === "decimal"}>
        <NumberField
          label={t("write.value")}
          value={text() === undefined ? undefined : Number(text())}
          onChange={setNumber}
          min={limits().min}
          max={limits().max}
          step={limits().step}
          decimals={limits().decimals}
          unit={unit()}
          steppers
          autoFocus
        />
      </Match>
      <Match when={kind() === "enum" && described()}>
        <RadioGroup label={t("write.value")} hideLabel options={options()} value={text()} onChange={setText} />
      </Match>
      <Match when={kind() === "enum"}>
        <Select label={t("write.value")} options={options()} value={text()} onChange={setText} block />
      </Match>
      <Match when={kind() === "time"}>
        <TimeField label={t("write.value")} value={text()} onChange={setText} step={15} steppers />
      </Match>
      <Match when={kind() === "timeRange"}>
        <Stack gap={4}>
          <Switch
            label={t("write.inUse")}
            description={t("write.inUseHint")}
            checked={text() !== undefined && text() !== ""}
            onChange={(on) => setText(on ? (writeText(props.value, props.param) ?? "06:00-22:00") : "")}
          />
          <Show when={text() !== ""}>
            <TimeField label={t("write.start")} value={range().start} onChange={(v) => setRange(v, range().end)} step={15} max="24:00" endOfDay steppers />
            <TimeField label={t("write.end")} value={range().end} onChange={(v) => setRange(range().start, v)} step={15} min={range().start} endOfDay steppers />
          </Show>
        </Stack>
      </Match>
    </Branch>
  );
}
