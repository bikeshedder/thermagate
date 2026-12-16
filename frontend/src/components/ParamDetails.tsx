import {
  Block,
  Cluster,
  Code,
  type Column,
  DescriptionList,
  type DescriptionItem,
  Dialog,
  Grid,
  Loadable,
  Stack,
  Table,
  Tag,
  Text,
  Time,
  TimeChart,
  useLocale,
} from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Match, Show, Switch, createEffect, createMemo, createSignal } from "solid-js";
import { type CatalogParam, localized, useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { language, t } from "../i18n";
import { deviceId, deviceName, hexId } from "../names";
import type { ParamValue as ParamValueType, Value } from "../schema";
import { type ChangeSource, type SettingChange, fetchHistory } from "./history";
import type { ParamEntry } from "./ParamTable";
import { ParamValue, ValueAge, ValueView, useNumberText } from "./ParamValue";
import { startText, WriteField } from "./WriteField";
import { useWrite } from "./write";

const SOURCE = {
  web: "param-details.source.web",
  homeAssistant: "param-details.source.homeAssistant",
  bus: "param-details.source.bus",
  detected: "param-details.source.detected",
} as const satisfies Record<ChangeSource, string>;

/** The limits and the factory setting of a param, as values of its type – shown like its value */
function limitsOf(param: CatalogParam): { min?: Value; max?: Value; step?: Value; factory?: Value } {
  const type = param.type;
  if ("Dec" in type) {
    const d = type.Dec;
    const dec = (v: string | null) => (v === null ? undefined : { Dec: v });
    return { min: dec(d.min), max: dec(d.max), step: dec(d.step), factory: dec(d.default) };
  }
  const int = "I8" in type ? (["I8", type.I8] as const) : "I16" in type ? (["I16", type.I16] as const) : "U16" in type ? (["U16", type.U16] as const) : undefined;
  if (int) {
    const [key, n] = int;
    const v = (x: number | null) => (x === null ? undefined : ({ [key]: x } as Value));
    return { min: v(n.min), max: v(n.max), step: v(n.step), factory: v(n.default) };
  }
  if ("Bool" in type) return { factory: type.Bool.default === null ? undefined : { Bool: type.Bool.default } };
  if ("Enum8" in type || "Enum16" in type) {
    const e = "Enum8" in type ? type.Enum8 : type.Enum16;
    return { factory: e.default ? ({ ["Enum8" in type ? "Enum8" : "Enum16"]: [e.default.value, e.default.code] } as Value) : undefined };
  }
  if ("Time" in type) return { factory: type.Time.default ? { Time: type.Time.default } : undefined };
  if ("TimeRange" in type) return { factory: type.TimeRange.default ? { TimeRange: type.TimeRange.default } : undefined };
  return {};
}

/**
 * A param in full, in a dialog: its value and how old it is – a field to
 * change it where it can be written, saved from the dialog –, what it is
 * (name, device, CAN ID, limits, factory setting) and its history: the
 * settings changes of a writable param, the last 24 hours of a recorded one.
 */
export function ParamDetails(props: { entry: ParamEntry | undefined; onClose: () => void }) {
  const { params } = useCatalog();
  const state = useParamState();
  const write = useWrite();
  // the last param stays while the dialog closes: its content goes out with it
  const shown = createMemo<ParamEntry | undefined>((prev) => props.entry ?? prev);
  const param = () => {
    const e = shown();
    return e ? params().get(e.param) : undefined;
  };
  const value = () => {
    const e = shown();
    return e ? state.devices[e.device]?.[e.param] : undefined;
  };
  const current = () => {
    const v = value();
    return typeof v === "object" ? v.Value : undefined;
  };
  // the field's text once edited – until then it follows the current value; each opening starts afresh
  const [edit, setEdit] = createSignal<{ text: string | undefined }>();
  createEffect(
    () => props.entry,
    (entry) => {
      if (entry) setEdit(undefined);
    },
  );
  const start = () => {
    const p = param();
    return p ? startText(p, current()) : undefined;
  };
  const text = () => {
    const e = edit();
    return e ? e.text : start();
  };
  const changed = () => {
    const e = edit();
    return !!e && e.text !== start();
  };
  const save = async () => {
    const e = shown();
    const p = param();
    const v = text();
    if (!e || !p) return;
    if (v === undefined) throw new Error(t("write.error.empty"));
    await write(e.device, p.name, v);
  };
  const submit = () => (param()?.write ? save : undefined);
  const title = () => {
    const p = param();
    return (p && localized(p.label, language())) || shown()?.param;
  };

  return (
    <Dialog
      open={!!props.entry}
      onClose={props.onClose}
      title={title()}
      size="xl"
      onSubmit={submit()}
      submitLabel={t("write.save")}
      submitDisabled={!changed()}
    >
      <Show when={shown()}>
        {(entry) => (
          <Show when={param()} fallback={<Text tone="muted">{t("pages.missingParam", { name: entry().param })}</Text>}>
            {(p) => (
              <Stack gap={6}>
                {/* the value beside what the param is; the history below both */}
                <Grid min="18rem" fit gap={6} align="start">
                  <Stack gap={2} align="center">
                    <Show
                      when={p().write}
                      fallback={
                        <Text size="xl" weight="semibold" tabular>
                          <ParamValue value={value()} param={p()} />
                        </Text>
                      }
                    >
                      <WriteField param={p()} value={current()} text={text()} onText={(v) => setEdit({ text: v })} />
                    </Show>
                  </Stack>
                  <Facts device={entry().device} param={p()} value={value()} />
                </Grid>
                <Block title={t("param-details.history")} level={3}>
                  <Loadable label={t("param-details.historyLoading")} errorTitle={t("param-details.historyError")}>
                    <HistoryView device={entry().device} param={p()} />
                  </Loadable>
                </Block>
              </Stack>
            )}
          </Show>
        )}
      </Show>
    </Dialog>
  );
}

/** The data bytes as the bus carried them ("01 04") and as one unsigned number (260) */
function RawValue(props: { raw: number[] }) {
  const locale = useLocale();
  return (
    <Cluster gap={2}>
      <Code plain>{props.raw.map((b) => b.toString(16).padStart(2, "0")).join(" ")}</Code>
      <Text tone="muted" tabular>
        {t("param-details.rawNumber", { n: locale.number(props.raw.reduce((n, b) => n * 256 + b, 0), { useGrouping: false }) })}
      </Text>
    </Cluster>
  );
}

/** What a param is: name, device, CAN ID, access, its raw value, when it was last read, range and steps, factory setting */
function Facts(props: { device: string; param: CatalogParam; value: ParamValueType | undefined }) {
  const numberText = useNumberText();
  const limits = () => limitsOf(props.param);
  const range = (): string | undefined => {
    const l = limits();
    if (!l.min && !l.max) return undefined;
    return t("param-details.rangeValue", { min: numberText(l.min, props.param) ?? "–", max: numberText(l.max, props.param) ?? "–" });
  };
  const access = () => (props.param.write ? t("param-details.writable") : props.param.read ? t("param-details.readOnly") : t("pages.notReadable"));
  /** A name with its protocol ID beside it, as a badge */
  const named = (name: JSX.Element, id: string | undefined) => (
    <Cluster gap={2}>
      <span>{name}</span>
      <Show when={id}>{(hex) => <Tag mono>{hex()}</Tag>}</Show>
    </Cluster>
  );
  const device = () => deviceId(props.device);
  const items = (): DescriptionItem[] => [
    { label: t("param-details.device"), value: named(deviceName(props.device), device() === undefined ? undefined : hexId(device()!, 3)) },
    { label: t("param-details.param"), value: named(<Code plain>{props.param.name}</Code>, hexId(props.param.id, 4)) },
    { label: t("param-details.access"), value: access() },
    ...(typeof props.value === "object"
      ? [
          { label: t("param-details.raw"), value: <RawValue raw={props.value.raw} /> },
          { label: t("param-details.lastRead"), value: <ValueAge value={props.value} /> },
        ]
      : []),
    ...(range() ? [{ label: t("param-details.range"), value: range() }] : []),
    ...(limits().step ? [{ label: t("param-details.step"), value: numberText(limits().step, props.param) }] : []),
    ...(limits().factory ? [{ label: t("param-details.factory"), value: <ValueView value={limits().factory} param={props.param} /> }] : []),
  ];
  return <DescriptionList items={items()} />;
}

function HistoryView(props: { device: string; param: CatalogParam }) {
  const history = createMemo(() => fetchHistory(props.device, props.param));
  const numberText = useNumberText();
  const seconds = (t: number) => t * 1000;
  const changeColumns = (): Column<SettingChange>[] => [
    { key: "t", header: t("param-details.when"), nowrap: true, cell: (c) => <Time value={seconds(c.t)} format="dateTime" /> },
    {
      key: "change",
      header: t("param-details.change"),
      nowrap: true,
      cell: (c) => (
        <Text tabular>
          <ValueView value={c.old ?? undefined} param={props.param} /> → <ValueView value={c.new ?? undefined} param={props.param} />
        </Text>
      ),
    },
    { key: "source", header: t("param-details.by"), cell: (c) => (c.source ? t(SOURCE[c.source]) : "–"), hideNarrow: true },
  ];
  type StateRow = { t: number; value: Value | null };
  const stateColumns = (): Column<StateRow>[] => [
    { key: "t", header: t("param-details.when"), nowrap: true, cell: (r) => <Time value={seconds(r.t)} format="dateTime" /> },
    {
      key: "value",
      header: t("param-details.state"),
      cell: (r) => (r.value === null ? <Tag tone="unknown">{t("param-details.unknown")}</Tag> : <ValueView value={r.value} param={props.param} />),
    },
  ];
  const h = () => history();
  return (
    <Switch>
      <Match when={h().kind === "disabled"}>
        <Text tone="muted">{t("param-details.historyDisabled")}</Text>
      </Match>
      <Match when={h().kind === "notRecorded"}>
        <Text tone="muted">{t("param-details.notRecorded")}</Text>
      </Match>
      <Match when={h().kind === "settings" && h()}>
        {(s) => {
          const changes = () => (s() as { changes: SettingChange[] }).changes;
          return (
            <Show when={changes().length} fallback={<Text tone="muted">{t("param-details.noChanges")}</Text>}>
              <Table label={t("param-details.history")} columns={changeColumns()} rows={changes()} rowKey={(c) => `${c.t}`} density="compact" />
            </Show>
          );
        }}
      </Match>
      <Match when={h().kind === "series" && h()}>
        {(s) => {
          const points = () => (s() as { points: [number, number, number, number][] }).points;
          const values = () => points().map((p) => p[1]);
          return (
            <Stack gap={2}>
              <Text tone="muted">{t("param-details.last24h")}</Text>
              <TimeChart
                label={t("param-details.history")}
                series={[{ label: localized(props.param.label, language()) || props.param.name, values: values() }]}
                times={points().map((p) => seconds(p[0]))}
                min={Math.min(0, ...points().map((p) => Math.floor(p[2])))}
                format={(v) => numberText({ Dec: v.toFixed(1) }, props.param) ?? String(v)}
                kind="line"
              />
            </Stack>
          );
        }}
      </Match>
      <Match when={h().kind === "states" && h()}>
        {(s) => {
          const rows = (): StateRow[] => {
            const st = s() as { initial: Value | null; changes: [number, Value | null][] };
            return st.changes.map(([t, value]) => ({ t, value })).reverse();
          };
          return (
            <Show when={rows().length} fallback={<Text tone="muted">{t("param-details.noStateChanges")}</Text>}>
              <Stack gap={2}>
                <Text tone="muted">{t("param-details.last24h")}</Text>
                <Table label={t("param-details.history")} columns={stateColumns()} rows={rows()} rowKey={(r) => `${r.t}`} density="compact" />
              </Stack>
            </Show>
          );
        }}
      </Match>
    </Switch>
  );
}
