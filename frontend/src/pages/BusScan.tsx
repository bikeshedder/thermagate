import { Button, Code, type Column, EmptyState, ObjectHeader, PageContent, Table, Tag, Text, Time, useToast } from "@kiesel-ui/kiesel";
import { Radar as RadarIcon, RefreshCw as RefreshCwIcon } from "lucide";
import { Show, createMemo, createSignal, onCleanup } from "solid-js";
import { apiUrl } from "../config";
import { useSocket } from "../contexts/socket";
import { t } from "../i18n";
import { deviceName } from "../names";
import { type DeviceStatus, ScanState, type ScannedDevice } from "../schema";

const STATUS_LABEL = {
  found: "scan.status.found",
  lost: "scan.status.lost",
  missing: "scan.status.missing",
  not_scanned: "scan.status.notScanned",
} as const satisfies Record<DeviceStatus, string>;

const STATUS_TONE = {
  found: "success",
  lost: "warning",
  missing: "danger",
  not_scanned: "neutral",
} as const satisfies Record<DeviceStatus, string>;

/** The module the RoCon's bus scan finds at an address – its name in the scan, the index it shows and the step of the scan */
function module(id: number): { label: string; index?: number; order: number } {
  if (id >= 0x180 && id <= 0x187) return { label: t("scan.module.boiler"), index: id - 0x180, order: 0 };
  if (id >= 0x600 && id <= 0x60f) return { label: t("scan.module.mixer"), index: id - 0x600, order: 1 };
  if (id >= 0x300 && id <= 0x30f) return { label: t("scan.module.operating"), index: id - 0x300, order: 2 };
  return { label: t("scan.module.other"), order: 3 };
}

const hex = (n: number) => n.toString(16).padStart(4, "0");

/** The devices the bus scan found, the configured ones it didn't, and a button to scan again */
export function BusScan() {
  const { socket } = useSocket();
  const toast = useToast();
  const [state, setState] = createSignal<ScanState>();
  const [requested, setRequested] = createSignal(false);

  const update = (raw: unknown) => {
    const res = ScanState.safeParse(raw);
    if (res.success) setState(res.data);
    else console.warn("Unsupported bus scan state:", raw, res.error);
  };
  socket.on("bus_scan", update);
  onCleanup(() => socket.off("bus_scan", update));
  fetch(apiUrl("bus_scan"))
    .then((response) => (response.ok ? response.json() : undefined))
    .then((raw) => raw && update(raw))
    .catch((e) => console.warn("Can't load the bus scan:", e));

  const scan = async () => {
    setRequested(true);
    try {
      const response = await fetch(apiUrl("bus_scan"), { method: "POST" });
      if (!response.ok) throw new Error((await response.text()) || response.statusText);
      update(await response.json());
    } catch (e) {
      toast({ title: t("scan.failed"), description: e instanceof Error ? e.message : String(e), tone: "danger" });
    } finally {
      setRequested(false);
    }
  };

  const scanning = () => requested() || (state()?.scanning ?? false);
  // in the order of the RoCon's scan: boiler, mixer, operating modules, then the others
  const devices = createMemo(() =>
    [...(state()?.devices ?? [])].sort((a, b) => module(a.device.id).order - module(b.device.id).order || a.device.id - b.device.id),
  );

  const columns = (): Column<ScannedDevice>[] => [
    {
      key: "device",
      header: t("scan.device"),
      nowrap: true,
      cell: (d) => deviceName(d.device.name),
      detail: (d) => {
        const m = module(d.device.id);
        return m.index === undefined ? m.label : t("scan.moduleIndex", { module: m.label, index: m.index });
      },
    },
    {
      key: "status",
      header: t("scan.statusHeader"),
      nowrap: true,
      cell: (d) => (
        <Tag size="sm" tone={STATUS_TONE[d.status]} dot>
          {t(STATUS_LABEL[d.status])}
        </Tag>
      ),
    },
    {
      key: "moduleId",
      header: t("scan.moduleId"),
      nowrap: true,
      hideNarrow: true,
      cell: (d) => (d.module_id === null ? undefined : <Code plain>{hex(d.module_id)}</Code>),
    },
    { key: "software", header: t("scan.software"), nowrap: true, hideNarrow: true, cell: (d) => <Text tabular>{d.sw_version ?? ""}</Text> },
    {
      key: "params",
      header: t("scan.params"),
      align: "end",
      nowrap: true,
      cell: (d) => <Text tabular>{d.params}</Text>,
      detail: (d) => (d.params === 0 ? undefined : d.active ? t("scan.active") : t("scan.inactive")),
    },
  ];

  return (
    <>
      <ObjectHeader
        icon={RadarIcon}
        title={t("scan.title")}
        description={t("scan.description")}
        actions={
          <Button variant="primary" icon={RefreshCwIcon} loading={scanning()} loadingLabel={t("scan.scanning")} onClick={scan}>
            {t("scan.scan")}
          </Button>
        }
      />
      <PageContent gap={6}>
        <Show when={state()?.finished_at}>
          {(at) => (
            <Text tone="muted">
              {t("scan.lastScan")} <Time value={at()} />
            </Text>
          )}
        </Show>
        <Show
          when={devices().length > 0}
          fallback={<EmptyState icon={RadarIcon} title={t("scan.empty.title")} description={t("scan.empty.description")} />}
        >
          <Table label={t("scan.title")} columns={columns()} rows={devices()} rowKey={(d) => String(d.device.id)} density="compact" />
        </Show>
      </PageContent>
    </>
  );
}
