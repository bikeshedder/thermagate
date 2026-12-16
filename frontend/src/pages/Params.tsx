import { Code, type Column, EmptyState, FilterBar, type FilterValues, Highlight, ObjectHeader, PageContent, Table, Text } from "@kiesel-ui/kiesel";
import { SearchX as SearchXIcon, TableProperties as TablePropertiesIcon, Unplug as UnplugIcon } from "lucide";
import { useLocation, useSearchParams } from "@solidjs/router";
import { Show, createMemo, createSignal } from "solid-js";
import { ParamDetails } from "../components/ParamDetails";
import { ParamValue, ValueAge } from "../components/ParamValue";
import { localized, useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { language, t } from "../i18n";
import { deviceName } from "../names";

/** One row of the table: a param of a device */
interface Row {
  device: string;
  name: string;
}

/** Every value the gateway holds, grouped by device – searchable by name and label */
export function Params() {
  const state = useParamState();
  const { params } = useCatalog();
  // the search lives in the URL (?q=): a link – the jump palette's – opens the table searched
  // read from the plain search string: the router's query object makes a memo on first read (RUN_WITH_ANCESTOR_OWNER)
  const location = useLocation();
  const [, setSearchParams] = useSearchParams<{ q?: string }>();
  const search = () => new URLSearchParams(location.search).get("q") ?? "";
  const setSearch = (q: string) => setSearchParams({ q: q || undefined }, { replace: true });
  const [filters, setFilters] = createSignal<FilterValues>({});
  // the param whose details are open
  const [open, setOpen] = createSignal<Row>();
  const query = createMemo(() => search().trim().toLowerCase());

  const devices = createMemo(() => Object.keys(state.devices).sort());
  const label = (name: string) => {
    const param = params().get(name);
    return param ? localized(param.label, language()) : "";
  };
  const matches = (name: string) => {
    const q = query();
    return !q || name.toLowerCase().includes(q) || label(name).toLowerCase().includes(q);
  };
  const shown = createMemo(() => {
    const chosen = filters().device ?? [];
    return devices()
      .filter((device) => !chosen.length || chosen.includes(device))
      .map((device) => ({ device, names: Object.keys(state.devices[device]).sort().filter(matches) }))
      .filter((d) => d.names.length > 0);
  });
  const results = () => shown().reduce((n, d) => n + d.names.length, 0);
  /** All shown params in one list: a grouped table renders only the rows in view */
  const rows = createMemo(() => shown().flatMap((d) => d.names.map((name): Row => ({ device: d.device, name }))));

  const columns = (): Column<Row>[] => [
    {
      key: "name",
      header: t("params.name"),
      width: "45%",
      cell: ({ name }) => (
        <Code plain>
          <Highlight text={name} query={query()} />
        </Code>
      ),
      detail: ({ name }) => (label(name) ? <Highlight text={label(name)} query={query()} /> : undefined),
    },
    {
      key: "value",
      header: t("params.value"),
      cell: ({ device, name }) => (
        <Text tabular>
          <ParamValue value={state.devices[device]?.[name]} param={params().get(name)} />
        </Text>
      ),
    },
    {
      key: "age",
      header: t("params.age"),
      nowrap: true,
      hideNarrow: true,
      cell: ({ device, name }) => <ValueAge value={state.devices[device]?.[name]} />,
    },
  ];

  return (
    <>
      <ObjectHeader icon={TablePropertiesIcon} title={t("params.title")} description={t("params.description")} />
      <PageContent gap={6}>
        <FilterBar
          search={{ value: search(), onInput: setSearch, placeholder: t("params.search") }}
          filters={[
            {
              id: "device",
              label: t("params.device"),
              multiple: true,
              display: "menu",
              options: devices().map((device) => ({ value: device, label: deviceName(device), count: Object.keys(state.devices[device]).length })),
            },
          ]}
          value={filters()}
          onChange={setFilters}
          results={results()}
        />
        <Show
          when={devices().length > 0}
          fallback={<EmptyState icon={UnplugIcon} title={t("params.waiting.title")} description={t("params.waiting.description")} />}
        >
          <Show
            when={shown().length > 0}
            fallback={<EmptyState icon={SearchXIcon} title={t("params.noMatch.title")} description={t("params.noMatch.description")} />}
          >
            <Table
              label={t("params.title")}
              columns={columns()}
              rows={rows()}
              rowKey={(r) => `${r.device}.${r.name}`}
              rowGroup={(r) => r.device}
              groupHeader={(device) => deviceName(device)}
              rowLabel={(r) => label(r.name) || r.name}
              onRowClick={setOpen}
              density="compact"
            />
          </Show>
        </Show>
      </PageContent>
      <ParamDetails entry={open() && { device: open()!.device, param: open()!.name }} onClose={() => setOpen(undefined)} />
    </>
  );
}
