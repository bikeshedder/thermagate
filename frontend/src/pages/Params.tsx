import { Block, Code, type Column, EmptyState, FilterBar, type FilterValues, Highlight, ObjectHeader, PageContent, Table, Text } from "@kiesel-ui/kiesel";
import { SearchX as SearchXIcon, TableProperties as TablePropertiesIcon, Unplug as UnplugIcon } from "lucide";
import { For, Show, createMemo, createSignal } from "solid-js";
import { ParamValue } from "../components/ParamValue";
import { localized, useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { language, t } from "../i18n";
import { deviceName } from "../names";

/** Every value the gateway holds, one table per device – searchable by name and label */
export function Params() {
  const state = useParamState();
  const { params } = useCatalog();
  const [search, setSearch] = createSignal("");
  const [filters, setFilters] = createSignal<FilterValues>({});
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

  const columns = (device: string): Column<string>[] => [
    {
      key: "name",
      header: t("params.name"),
      width: "45%",
      cell: (name) => (
        <Code plain>
          <Highlight text={name} query={query()} />
        </Code>
      ),
      detail: (name) => (label(name) ? <Highlight text={label(name)} query={query()} /> : undefined),
    },
    {
      key: "value",
      header: t("params.value"),
      cell: (name) => (
        <Text tabular>
          <ParamValue value={state.devices[device]?.[name]} param={params().get(name)} />
        </Text>
      ),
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
            <For each={shown()} keyed={(d) => d.device}>
              {(d) => (
                <Block title={deviceName(d().device)} level={2}>
                  <Table
                    label={deviceName(d().device)}
                    columns={columns(d().device)}
                    rows={d().names}
                    rowKey={(name) => name}
                    density="compact"
                  />
                </Block>
              )}
            </For>
          </Show>
        </Show>
      </PageContent>
    </>
  );
}
