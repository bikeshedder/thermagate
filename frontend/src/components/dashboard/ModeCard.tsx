import { Button, Card, Cluster, SegmentedControl, Select, Stack, Text, useDevice } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { CalendarDays as CalendarDaysIcon, Droplet as DropletIcon, LogOut as LogOutIcon, PartyPopper as PartyPopperIcon, SlidersHorizontal as SlidersIcon } from "lucide";
import { Show, createMemo, createSignal } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { useWrite } from "../write";
import { useLive } from "./live";

/** The modes chosen here; Party and Vacation have their own pages, Manual is for the installer */
const MODES = ["Standby", "Auto1", "Auto2", "Heating", "Reduce", "Summer", "Cooling"];

/** Shorter labels where the room is short */
const SHORT: Record<string, () => string> = {
  Auto1: () => t("dashboard.mode.auto", { n: 1 }),
  Auto2: () => t("dashboard.mode.auto", { n: 2 }),
};

/** The operating mode and the actions used most */
export function ModeCard(): JSX.Element {
  const live = useLive();
  const write = useWrite();
  const { params } = useCatalog();
  const [pending, setPending] = createSignal<string>();
  const [error, setError] = createSignal<string>();
  const device = useDevice();
  const narrow = () => device.narrow();

  const options = createMemo(() =>
    variantsOf(params().get("operating_mode"))
      .filter((v) => MODES.includes(v.code))
      .sort((a, b) => MODES.indexOf(a.code) - MODES.indexOf(b.code))
      .map((v) => ({ value: v.code, label: localized(v.label, language()), short: SHORT[v.code]?.() })),
  );
  const current = () => pending() ?? live.code("hg1", "operating_mode");
  const other = () => {
    const code = live.code("hg1", "operating_mode");
    if (!code || MODES.includes(code)) return undefined;
    const variant = variantsOf(params().get("operating_mode")).find((v) => v.code === code);
    return variant ? localized(variant.label, language()) : code;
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
  const setMode = (code: string) => run(code, () => write("hg1", "operating_mode", code));
  const loading = () => live.bool("hg1", "load_hot_water") === true;

  return (
    <Card
      title={t("dashboard.mode.title")}
      icon={SlidersIcon}
      level={2}
      subtitle={<Show when={other()}>{(label) => t("dashboard.mode.other", { mode: label() })}</Show>}
    >
      <Stack gap={4}>
        <Show
          when={narrow()}
          fallback={<SegmentedControl label={t("dashboard.mode.title")} hideLabel options={options()} value={current()} onChange={setMode} block />}
        >
          <Select label={t("dashboard.mode.title")} hideLabel options={options()} value={current()} onChange={setMode} block />
        </Show>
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
          <Button.Link href="/pages/time-program/party" icon={PartyPopperIcon}>
            {t("dashboard.mode.party")}
          </Button.Link>
          <Button.Link href="/pages/time-program/absent" icon={LogOutIcon}>
            {t("dashboard.mode.away")}
          </Button.Link>
          <Button.Link href="/pages/time-program/holiday" icon={CalendarDaysIcon}>
            {t("dashboard.mode.holiday")}
          </Button.Link>
        </Cluster>
        <Show when={error()}>{(message) => <Text tone="danger">{message()}</Text>}</Show>
      </Stack>
    </Card>
  );
}
