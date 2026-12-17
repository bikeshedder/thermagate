import { Avatar, Button, Card, Cluster, Dialog, RadioGroup, Stack, Text } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import {
  CalendarClock as CalendarClockIcon,
  CalendarDays as CalendarDaysIcon,
  Droplet as DropletIcon,
  Flame as FlameIcon,
  Hand as HandIcon,
  type IconNode,
  LogOut as LogOutIcon,
  Moon as MoonIcon,
  PartyPopper as PartyPopperIcon,
  Plane as PlaneIcon,
  Power as PowerIcon,
  SlidersHorizontal as SlidersIcon,
  Snowflake as SnowflakeIcon,
  Sun as SunIcon,
} from "lucide";
import { Show, createMemo, createSignal } from "solid-js";
import { localized, useCatalog, variantsOf } from "../../contexts/catalog";
import { language, t } from "../../i18n";
import { useWrite } from "../write";
import { useLive } from "./live";

/** The modes chosen here; Party and Vacation have their own pages, Manual is for the installer */
const MODES = ["Standby", "Auto1", "Auto2", "Heating", "Reduce", "Summer", "Cooling"];

const ICON: Record<string, IconNode> = {
  Standby: PowerIcon,
  Auto1: CalendarClockIcon,
  Auto2: CalendarClockIcon,
  Heating: FlameIcon,
  Reduce: MoonIcon,
  Summer: SunIcon,
  Cooling: SnowflakeIcon,
  Manual: HandIcon,
  Party: PartyPopperIcon,
  Vacation: PlaneIcon,
};

/** What a mode does, in one line */
const ABOUT: Record<string, () => string> = {
  Standby: () => t("dashboard.mode.about.Standby"),
  Auto1: () => t("dashboard.mode.about.Auto1"),
  Auto2: () => t("dashboard.mode.about.Auto2"),
  Heating: () => t("dashboard.mode.about.Heating"),
  Reduce: () => t("dashboard.mode.about.Reduce"),
  Summer: () => t("dashboard.mode.about.Summer"),
  Cooling: () => t("dashboard.mode.about.Cooling"),
};

/** The operating mode and the actions used most; the mode changes only after a confirmation */
export function ModeCard(): JSX.Element {
  const live = useLive();
  const write = useWrite();
  const { params } = useCatalog();
  const [pending, setPending] = createSignal<string>();
  const [error, setError] = createSignal<string>();
  const [choosing, setChoosing] = createSignal(false);
  const [choice, setChoice] = createSignal<string>();

  const variants = () => variantsOf(params().get("operating_mode"));
  const label = (code: string) => {
    const variant = variants().find((v) => v.code === code);
    return variant ? localized(variant.label, language()) : code;
  };
  const options = createMemo(() =>
    variants()
      .filter((v) => MODES.includes(v.code))
      .sort((a, b) => MODES.indexOf(a.code) - MODES.indexOf(b.code))
      .map((v) => ({ value: v.code, label: localized(v.label, language()), description: ABOUT[v.code]?.(), icon: ICON[v.code] })),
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
            <Avatar name={current() ? label(current()!) : "–"} icon={ICON[current() ?? ""] ?? SlidersIcon} />
            <Stack gap={0}>
              <Text weight="semibold">{current() ? label(current()!) : t("dashboard.status.unknown")}</Text>
              <Show when={current()}>
                {(code) => (
                  <Text tone="muted" size="sm">
                    {ABOUT[code()]?.() ?? t("dashboard.mode.about.other")}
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
        submitIcon={changed() ? ICON[changed()!] : undefined}
        submitDisabled={!changed()}
      >
        <RadioGroup label={t("dashboard.mode.title")} hideLabel options={options()} value={choice()} onChange={setChoice} />
      </Dialog>
    </Card>
  );
}
