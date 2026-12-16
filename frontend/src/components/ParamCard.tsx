import { Alert, Button, Card, Cluster, Code, Tag, Text } from "@kiesel-ui/kiesel";
import { Pencil as PencilIcon } from "lucide";
import { Show, createSignal } from "solid-js";
import { localized, useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { language, t } from "../i18n";
import { deviceName } from "../names";
import { ParamValue, ValueAge } from "./ParamValue";
import { WriteDialog } from "./WriteDialog";

/** One param of a page: its label and name, the device it belongs to, whether it can be written – and its value */
export function ParamCard(props: { device: string; name: string }) {
  const { params } = useCatalog();
  const state = useParamState();
  const param = () => params().get(props.name);
  const [editing, setEditing] = createSignal(false);
  const current = () => {
    const value = state.devices[props.device]?.[props.name];
    return typeof value === "object" ? value.Value : undefined;
  };
  return (
    <Show when={param()} fallback={<Alert tone="danger" title={t("pages.missingParam", { name: props.name })} />}>
      {(p) => (
        <Card
          title={localized(p().label, language())}
          subtitle={<Code plain>{props.name}</Code>}
          actions={
            <Show when={p().write}>
              <Button variant="ghost" iconOnly icon={PencilIcon} label={t("write.change")} onClick={() => setEditing(true)} />
            </Show>
          }
          footer={
            <Cluster gap={2}>
              <Tag mono>
                {deviceName(props.device)}
              </Tag>
              <Show when={!p().read}>
                <Tag tone="unknown">
                  {t("pages.notReadable")}
                </Tag>
              </Show>
              <ValueAge value={state.devices[props.device]?.[props.name]} />
            </Cluster>
          }
        >
          <Text size="lg" weight="semibold" tabular>
            <ParamValue value={state.devices[props.device]?.[props.name]} param={p()} />
          </Text>
          <Show when={p().write}>
            <WriteDialog open={editing()} onClose={() => setEditing(false)} device={props.device} param={p()} value={current()} />
          </Show>
        </Card>
      )}
    </Show>
  );
}
