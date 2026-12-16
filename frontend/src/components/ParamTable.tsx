import { type Column, Table, type TableHandle, Text } from "@kiesel-ui/kiesel";
import { createSignal, onCleanup } from "solid-js";
import { localized, useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { language, t } from "../i18n";
import { addJumpTarget } from "./JumpPalette";
import { ParamDetails } from "./ParamDetails";
import { ParamValue } from "./ParamValue";

/** A param as a page lists it */
export type ParamEntry = { device: string; param: string };

const keyOf = (e: ParamEntry) => `${e.device}.${e.param}`;

/**
 * The params of a page as a table: each by its label with its value. A row
 * opens the param's details – name, device, limits, history, and changing it
 * where it can be written. A jump to one of them points at its row.
 */
export function ParamTable(props: { entries: ParamEntry[]; label: string }) {
  const { params } = useCatalog();
  const state = useParamState();
  const [open, setOpen] = createSignal<ParamEntry>();
  let table: TableHandle | undefined;
  onCleanup(
    addJumpTarget({
      has: (key) => props.entries.some((e) => keyOf(e) === key),
      highlight: (key) => table?.highlightRow(key),
    }),
  );

  const label = (e: ParamEntry) => {
    const param = params().get(e.param);
    return (param && localized(param.label, language())) || e.param;
  };
  const columns = (): Column<ParamEntry>[] => [
    { key: "label", header: t("params.name"), cell: (e) => label(e) },
    {
      key: "value",
      header: t("params.value"),
      cell: (e) => (
        <Text tabular>
          <ParamValue value={state.devices[e.device]?.[e.param]} param={params().get(e.param)} />
        </Text>
      ),
    },
  ];

  return (
    <>
      <Table
        label={props.label}
        columns={columns()}
        rows={props.entries}
        rowKey={keyOf}
        rowLabel={label}
        onRowClick={setOpen}
        ref={(h) => (table = h)}
      />
      <ParamDetails entry={open()} onClose={() => setOpen(undefined)} />
    </>
  );
}
