import { Alert, Block, Button, Card, Cluster, Grid, NumberField, Stack, Text, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { PartyPopper as PartyPopperIcon, Plane as PlaneIcon, Play as PlayIcon, Square as SquareIcon } from "lucide";
import { For, Show, createSignal } from "solid-js";
import type { CatalogPage } from "../contexts/catalog";
import { useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { t } from "../i18n";
import { ParamCard } from "./ParamCard";
import { useNumberText } from "./ParamValue";
import { useWrite } from "./write";

/** Party and Absent run up to six hours, in quarter hours */
const MAX_MINUTES = 360;
const STEP = 15;

/**
 * The Party and Absent programs: started for a time – Party heats to room
 * setpoint 1, Absent holds the absence temperature – and ended early by
 * setting the time back to zero.
 */
export function SpecialView(props: { page: CatalogPage }): JSX.Element {
  const { params } = useCatalog();
  const state = useParamState();
  const locale = useLocale();
  const write = useWrite();
  const numberText = useNumberText();

  const entry = () => props.page.params?.find((p) => p.param === "party" || p.param === "absent");
  const party = () => entry()?.param === "party";
  const device = () => entry()?.device ?? "";
  const others = () => (props.page.params ?? []).filter((p) => p.param !== entry()?.param);
  const value = (name: string) => state.devices[device()]?.[name];
  const minutes = () => {
    const s = value(entry()?.param ?? "");
    const v = typeof s === "object" ? s.Value : null;
    return v && "I16" in v ? (v.I16 ?? undefined) : undefined;
  };
  const temperature = () => {
    const name = party() ? "room_temp_target_1" : "room_temp_absent";
    const s = value(name);
    return (typeof s === "object" && numberText(s.Value, params().get(name))) || "–";
  };

  const [duration, setDuration] = createSignal<number | undefined>(120);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string>();
  const run = async (n: number) => {
    setBusy(true);
    setError(undefined);
    try {
      await write(device(), entry()!.param, String(n));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const valid = () => {
    const d = duration();
    return d !== undefined && d > 0 && d <= MAX_MINUTES && d % STEP === 0;
  };

  return (
    <Stack gap={6}>
      <Grid min="300px" gap={4}>
        <Card
          icon={party() ? PartyPopperIcon : PlaneIcon}
          title={party() ? t("special.party") : t("special.absent")}
          subtitle={party() ? t("special.partyAbout", { temperature: temperature() }) : t("special.absentAbout", { temperature: temperature() })}
        >
          <Stack gap={3}>
            <Show when={error()}>
              <Alert tone="danger" title={t("special.notWritten")}>
                {error()}
              </Alert>
            </Show>
            <Show
              when={(minutes() ?? 0) > 0}
              fallback={
                <>
                  <NumberField
                    label={t("special.duration")}
                    format="duration"
                    min={STEP}
                    max={MAX_MINUTES}
                    step={STEP}
                    steppers
                    value={duration()}
                    onChange={setDuration}
                    disabled={busy() || minutes() === undefined}
                  />
                  <Cluster>
                    <Button icon={PlayIcon} loading={busy()} disabled={!valid() || minutes() === undefined} onClick={() => run(duration()!)}>
                      {t("special.start")}
                    </Button>
                  </Cluster>
                </>
              }
            >
              <Text size="lg" weight="semibold" tabular>
                {t("special.active", { duration: locale.duration(minutes() ?? 0) })}
              </Text>
              <Cluster>
                <Button icon={SquareIcon} loading={busy()} onClick={() => run(0)}>
                  {t("special.end")}
                </Button>
              </Cluster>
            </Show>
          </Stack>
        </Card>
      </Grid>
      <Show when={others().length}>
        <Block title={t("time-program.setpoints")} level={2}>
          <Grid min="300px" gap={4}>
            <For each={others()} keyed={(e) => `${e.device}.${e.param}`}>{(p) => <ParamCard device={p().device} name={p().param} />}</For>
          </Grid>
        </Block>
      </Show>
    </Stack>
  );
}
