import { Button, Cluster, Code, type Column, FilterBar, type FilterValues, ObjectHeader, Quota, Stack, Table, Tag, Text } from "@kiesel-ui/kiesel";
import { Activity as ActivityIcon, Pause as PauseIcon, Play as PlayIcon, Trash2 as TrashIcon } from "lucide";
import { createMemo, createSignal, onCleanup } from "solid-js";
import { ValueView } from "../components/ParamValue";
import { useCatalog } from "../contexts/catalog";
import { useSocket } from "../contexts/socket";
import { language, t } from "../i18n";
import { DEVICES, deviceName } from "../names";
import { type CanDevice, CanMessage, MessageType } from "../schema";

/** How many messages the monitor keeps – the oldest drop off */
const LIMIT = 2000;

type Row = CanMessage & { id: number; at: number };

const TYPE_LABEL = {
  Request: "can.type.request",
  Response: "can.type.response",
  Set: "can.type.set",
  Ping: "can.type.ping",
  Pong: "can.type.pong",
  Other: "can.type.other",
} as const satisfies Record<MessageType, string>;

const TYPE_TONE = {
  Request: "info",
  Response: "success",
  Set: "warning",
  Ping: "neutral",
  Pong: "neutral",
  Other: "unknown",
} as const satisfies Record<MessageType, string>;

const hex = (n: number, digits: number) => n.toString(16).padStart(digits, "0");

/** A device by its name – an unknown one by its address */
function DeviceCell(props: { device: CanDevice }) {
  return <>{props.device.name && props.device.name !== "other" ? deviceName(props.device.name) : <Code plain>{hex(props.device.id, 4)}</Code>}</>;
}

/** The messages on the CAN bus as they come in, decoded where the catalog knows the param */
export function CanMonitor() {
  const { socket } = useSocket();
  const { params } = useCatalog();
  const [messages, setMessages] = createSignal<Row[]>([]);
  const [paused, setPaused] = createSignal(false);
  const [filters, setFilters] = createSignal<FilterValues>({});
  let next = 0;

  const onMessage = (raw: unknown) => {
    if (paused()) return;
    const res = CanMessage.safeParse(raw);
    if (!res.success) {
      console.warn("Unsupported CAN message:", raw, res.error);
      return;
    }
    const row = { ...res.data, id: next++, at: Date.now() };
    setMessages((rows) => [...(rows.length >= LIMIT ? rows.slice(rows.length - LIMIT + 1) : rows), row]);
  };
  socket.on("can", onMessage);
  onCleanup(() => socket.off("can", onMessage));

  const paramName = (m: Row) => m.param.name ?? hex(m.param.id, 4);
  const matches = (id: string, value: string | null | undefined) => {
    const chosen = filters()[id];
    return !chosen?.length || (value != null && chosen.includes(value));
  };
  // oldest first, as the bus carries them: the live table follows the newest at the end
  const rows = createMemo(() =>
    messages().filter(
      (m) => matches("sender", m.sender.name) && matches("receiver", m.receiver.name) && matches("type", m.type) && matches("param", m.param.name),
    ),
  );

  // the devices the bus knows by name, and any other that has spoken since
  const deviceOptions = createMemo(() => {
    const keys = new Set(DEVICES.map((name) => name.toLowerCase()));
    for (const m of messages()) {
      for (const d of [m.sender, m.receiver]) if (d.name && d.name !== "other") keys.add(d.name);
    }
    return [...keys].map((key) => ({ value: key, label: deviceName(key) }));
  });
  const paramOptions = createMemo(() =>
    [...params().keys()].sort().map((name) => ({ value: name, label: name })),
  );

  const time = createMemo(() => new Intl.DateTimeFormat(language(), { hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" }));
  const columns = (): Column<Row>[] => [
    { key: "at", header: t("can.time"), nowrap: true, hideNarrow: true, cell: (m) => <Text tabular>{time().format(m.at)}</Text> },
    { key: "raw", header: t("can.raw"), nowrap: true, hideNarrow: true, cell: (m) => <Code plain>{m.raw.map((n) => hex(n, 2)).join(" ")}</Code> },
    { key: "sender", header: t("can.sender"), nowrap: true, cell: (m) => <DeviceCell device={m.sender} /> },
    { key: "receiver", header: t("can.receiver"), nowrap: true, cell: (m) => <DeviceCell device={m.receiver} /> },
    {
      key: "type",
      header: t("can.typeHeader"),
      nowrap: true,
      cell: (m) => (
        <Tag size="sm" tone={TYPE_TONE[m.type]}>
          {t(TYPE_LABEL[m.type])}
        </Tag>
      ),
    },
    { key: "param", header: t("can.param"), truncate: true, cell: (m) => <Text mono>{paramName(m)}</Text> },
    {
      key: "value",
      header: t("can.value"),
      align: "end",
      nowrap: true,
      cell: (m) =>
        m.type === "Response" || m.type === "Set" ? (
          <Text tabular>
            <ValueView value={m.value} param={m.param.name ? params().get(m.param.name) : undefined} />
          </Text>
        ) : undefined,
    },
  ];

  return (
    <>
      <ObjectHeader
        icon={ActivityIcon}
        title={t("can.title")}
        description={t("can.description")}
        status={
          <Tag tone={paused() ? "neutral" : "success"} dot>
            {paused() ? t("can.paused") : t("can.live")}
          </Tag>
        }
        actions={
          <Cluster gap={2}>
            <Button icon={paused() ? PlayIcon : PauseIcon} onClick={() => setPaused(!paused())}>
              {paused() ? t("can.resume") : t("can.pause")}
            </Button>
            <Button icon={TrashIcon} variant="ghost" disabled={!messages().length} onClick={() => setMessages([])}>
              {t("can.clear")}
            </Button>
          </Cluster>
        }
      />
      <Stack fill gutter padding={[6, 0, 0]} gap={4}>
        <FilterBar
          filters={[
            { id: "sender", label: t("can.sender"), options: deviceOptions(), multiple: true, display: "menu" },
            { id: "receiver", label: t("can.receiver"), options: deviceOptions(), multiple: true, display: "menu" },
            {
              id: "type",
              label: t("can.typeHeader"),
              options: MessageType.options.map((type) => ({ value: type, label: t(TYPE_LABEL[type]) })),
              multiple: true,
              display: "menu",
            },
            { id: "param", label: t("can.param"), options: paramOptions(), multiple: true, searchable: true, display: "menu" },
          ]}
          value={filters()}
          onChange={setFilters}
          results={rows().length}
          end={<Quota used={messages().length} total={LIMIT} label={t("can.messages")} variant="bar" size="sm" remaining={false} warn={2} critical={2} />}
        />
        <Table
          label={t("can.title")}
          columns={columns()}
          rows={rows()}
          rowKey={(m) => String(m.id)}
          density="compact"
          fill
          bleed
          live={!paused()}
          empty={<Text tone="muted">{paused() ? t("can.emptyPaused") : t("can.waiting")}</Text>}
        />
      </Stack>
    </>
  );
}
