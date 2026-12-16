import { Dialog, NumberField, Select, Stack, Switch, TimeField } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Pencil as PencilIcon } from "lucide";
import { Match, Show, Switch as Branch, createEffect, createSignal, untrack } from "solid-js";
import { type CatalogParam, localized, unitOf, variantsOf } from "../contexts/catalog";
import { language, t } from "../i18n";
import { deviceName } from "../names";
import type { Value } from "../schema";
import { unitSymbol, writeText } from "./ParamValue";
import { useWrite } from "./write";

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

/** min, max and step of a number param, as numbers */
function numberLimits(param: CatalogParam): { min?: number; max?: number; step?: number; decimals?: number } {
  const type = param.type;
  const num = (v: string | number | null | undefined) => (v === null || v === undefined ? undefined : Number(v));
  if ("Dec" in type) {
    const dec = type.Dec;
    return { min: num(dec.min), max: num(dec.max), step: num(dec.step) ?? 10 ** -dec.scale, decimals: dec.scale };
  }
  const int = "I8" in type ? type.I8 : "I16" in type ? type.I16 : "U16" in type ? type.U16 : undefined;
  return { min: num(int?.min), max: num(int?.max), step: num(int?.step) ?? 1, decimals: 0 };
}

/**
 * Changes a param's value on its device: a field as its type needs it,
 * filled with the current value. Saving writes it and waits until the gateway
 * read it back – an error (out of range, not taken, no answer) keeps the
 * dialog open and says so.
 */
export function WriteDialog(props: {
  open: boolean;
  onClose: () => void;
  device: string;
  param: CatalogParam;
  value: Value | undefined;
}): JSX.Element {
  const write = useWrite();
  const [text, setText] = createSignal<string | undefined>();
  const kind = () => kindOf(props.param);
  const limits = () => numberLimits(props.param);
  // each time it opens: the current value to start from
  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      const current = untrack(() => writeText(props.value, props.param));
      // a time range that isn't set: off ("")
      setText(current ?? (untrack(kind) === "timeRange" ? "" : undefined));
    },
  );

  const unit = () => {
    const u = unitOf(props.param);
    return u ? unitSymbol(u) : undefined;
  };
  const range = () => {
    const [start, end] = (text() ?? "").split("-");
    return { start: start?.trim() || undefined, end: end?.trim() || undefined };
  };
  const setRange = (start: string | undefined, end: string | undefined) => setText(start && end ? `${start}-${end}` : undefined);

  const save = async () => {
    const value = text();
    if (value === undefined) throw new Error(t("write.error.empty"));
    await write(props.device, props.param.name, value);
  };

  return (
    <Dialog
      open={props.open}
      onClose={props.onClose}
      size="sm"
      icon={PencilIcon}
      title={localized(props.param.label, language())}
      description={t("write.description", { device: deviceName(props.device) })}
      onSubmit={save}
      submitLabel={t("write.save")}
      submitDisabled={text() === undefined}
    >
      <Branch>
        <Match when={kind() === "bool"}>
          <Switch label={t("value.on")} checked={text() === "true"} onChange={(on) => setText(String(on))} />
        </Match>
        <Match when={kind() === "integer" || kind() === "decimal"}>
          <NumberField
            label={t("write.value")}
            value={text() === undefined ? undefined : Number(text())}
            onChange={(v) => setText(v === undefined ? undefined : v.toFixed(limits().decimals ?? 0))}
            min={limits().min}
            max={limits().max}
            step={limits().step}
            decimals={limits().decimals}
            unit={unit()}
            steppers
            autoFocus
          />
        </Match>
        <Match when={kind() === "enum"}>
          <Select
            label={t("write.value")}
            options={variantsOf(props.param).map((v) => ({ value: v.code, label: localized(v.label, language()) }))}
            value={text()}
            onChange={setText}
            block
          />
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
    </Dialog>
  );
}
