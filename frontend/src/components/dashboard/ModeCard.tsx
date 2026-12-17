import { Avatar, Button, Card, Cluster, Dialog, RadioGroup, Stack, Text } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { CalendarDays as CalendarDaysIcon, Droplet as DropletIcon, LogOut as LogOutIcon, PartyPopper as PartyPopperIcon, SlidersHorizontal as SlidersIcon } from "lucide";
import { Show, createMemo, createSignal } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { variantDescription, variantIcon, variantOf, variantOption } from "../enumOptions";
import { useWrite } from "../write";
import { useLive } from "./live";

/** The modes chosen here; Party and Vacation have their own pages, Manual is for the installer */
const MODES = ["Standby", "Auto1", "Auto2", "Heating", "Reduce", "Summer", "Cooling"];

/** The operating mode and the actions used most; the mode changes only after a confirmation */
export function ModeCard(): JSX.Element {
  const live = useLive();
  const write = useWrite();
  const { params } = useCatalog();
  const [pending, setPending] = createSignal<string>();
  const [error, setError] = createSignal<string>();
  const [choosing, setChoosing] = createSignal(false);
  const [choice, setChoice] = createSignal<string>();

  const param = () => params().get("operating_mode");
  const label = (code: string) => {
    const variant = variantOf(param(), code);
    return variant ? localized(variant.label, language()) : code;
  };
  const options = createMemo(() =>
    variantsOf(param())
      .filter((v) => MODES.includes(v.code))
      .sort((a, b) => MODES.indexOf(a.code) - MODES.indexOf(b.code))
      .map(variantOption),
  );
  const current = () => live.code("hg1", "operating_mode");
  const changed = () => {
    const code = choice();
    return code && code !== current() ? code : undefined;
  };

  const run = async (key: string, action: () => Promise<void>) => {
    setPending(key);
    setError(undefined);
    try {
      await action();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setPending(undefined);
    }
  };
  const open = () => {
    setChoice(current());
    setChoosing(true);
  };
  const loading = () => live.bool("hg1", "load_hot_water") === true;

  return (
    <Card title={t("dashboard.mode.title")} icon={SlidersIcon} level={2}>
      <Stack gap={4}>
        <Cluster gap={3} justify="between" align="center">
          <Cluster gap={3} align="center" nowrap>
            <Avatar name={current() ? label(current()!) : "–"} icon={variantIcon(variantOf(param(), current())) ?? SlidersIcon} />
            <Stack gap={0}>
              <Text weight="semibold">{current() ? label(current()!) : t("dashboard.status.unknown")}</Text>
              <Show when={current()}>
                {(code) => (
                  <Text tone="muted" size="sm">
                    {variantDescription(variantOf(param(), code())) ?? t("dashboard.mode.about.other")}
                  </Text>
                )}
              </Show>
            </Stack>
          </Cluster>
          <Button onClick={open}>
            {t("dashboard.mode.change")}
          </Button>
        </Cluster>
        <Cluster gap={2}>
          <Button
            variant="primary"
            icon={DropletIcon}
            loading={pending() === "hotWater"}
            disabled={loading()}
            onClick={() => run("hotWater", () => write("hg1", "load_hot_water", "true"))}
          >
            {loading() ? t("dashboard.mode.hotWaterRunning") : t("dashboard.mode.hotWater")}
          </Button>
          <Button.Link href="/heat-pump/time-program/party" icon={PartyPopperIcon}>
            {t("dashboard.mode.party")}
          </Button.Link>
          <Button.Link href="/heat-pump/time-program/absent" icon={LogOutIcon}>
            {t("dashboard.mode.away")}
          </Button.Link>
          <Button.Link href="/heat-pump/time-program/holiday" icon={CalendarDaysIcon}>
            {t("dashboard.mode.holiday")}
          </Button.Link>
        </Cluster>
        <Show when={error()}>{(message) => <Text tone="danger">{message()}</Text>}</Show>
      </Stack>
      <Dialog
        open={choosing()}
        onClose={() => setChoosing(false)}
        title={t("dashboard.mode.dialogTitle")}
        description={t("dashboard.mode.dialogText")}
        icon={SlidersIcon}
        onSubmit={async () => {
          const code = changed();
          if (code) await write("hg1", "operating_mode", code);
        }}
        submitLabel={t("dashboard.mode.switch")}
        submitIcon={variantIcon(variantOf(param(), changed()))}
        submitDisabled={!changed()}
      >
        <RadioGroup label={t("dashboard.mode.title")} hideLabel options={options()} value={choice()} onChange={setChoice} />
      </Dialog>
    </Card>
  );
}
