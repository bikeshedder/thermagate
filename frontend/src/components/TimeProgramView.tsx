import { Alert, Block, Button, Grid, Stack, UnsavedChangesBar, WeekSchedule, validateWeekSchedule, type WeekScheduleValue } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { RotateCcw as RotateCcwIcon } from "lucide";
import { For, Show, createMemo, createSignal } from "solid-js";
import { type CatalogPage, localized, useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { useSocket } from "../contexts/socket";
import { language, t } from "../i18n";
import { ParamCard } from "./ParamCard";
import { useLeaveGuard } from "./leaveGuard";
import { useNumberText } from "./ParamValue";
import { changedCycles, cycleParams, factoryWeek, programOf, programState, weekOf } from "./timeProgram";
import { useWrite } from "./write";

/**
 * A time program as a week: the RoCon's three switching cycles a day as
 * fixed periods, edited as a draft and saved together – only the cycles that
 * changed are written, one after another, each read back. Beside it the
 * setpoints the cycles heat to.
 */
export function TimeProgramView(props: { page: CatalogPage }): JSX.Element {
  const { params } = useCatalog();
  const state = useParamState();
  const { socket } = useSocket();
  const write = useWrite();
  const numberText = useNumberText();

  const names = () => (props.page.params ?? []).map((p) => p.param);
  const program = () => programOf(names()) ?? "";
  const device = () => props.page.params?.find((p) => p.param.startsWith(`${program()}_`))?.device ?? "";
  const cycles = createMemo(() => new Set(cycleParams(program())));
  /** The page's other params: the setpoints */
  const setpoints = () => (props.page.params ?? []).filter((p) => !cycles().has(p.param));

  const value = (name: string) => state.devices[device()]?.[name];
  const deviceWeek = createMemo(() => weekOf(program(), value));
  const status = () => programState(program(), value);

  const [draft, setDraft] = createSignal<WeekScheduleValue>();
  const [saving, setSaving] = createSignal(false);
  const [failures, setFailures] = createSignal<{ param: string; message: string }[]>([]);
  const shown = () => draft() ?? deviceWeek();
  const changes = () => {
    const d = draft();
    return d ? changedCycles(program(), deviceWeek(), d) : [];
  };
  const problems = () => {
    const d = draft();
    return d ? validateWeekSchedule(d, { overnight: false }).length : 0;
  };
  const pending = () => changes().length > 0 || problems() > 0;
  const attention = useLeaveGuard(pending);

  const save = async () => {
    if (problems() || saving()) return;
    setSaving(true);
    setFailures([]);
    const failed: { param: string; message: string }[] = [];
    for (const change of changes()) {
      try {
        await write(device(), change.param, change.value);
      } catch (e) {
        failed.push({ param: change.param, message: e instanceof Error ? e.message : String(e) });
      }
    }
    setSaving(false);
    setFailures(failed);
    // all written: the device's week is what is shown now; else the draft keeps what is left to save
    if (!failed.length) setDraft(undefined);
  };
  const discard = () => {
    setDraft(undefined);
    setFailures([]);
  };
  const reread = () => socket.emit("read", { params: props.page.params ?? [] });

  /** A setpoint's value as text – "–" while it isn't known */
  const setpoint = (name: string) => {
    const s = value(name);
    return (typeof s === "object" && numberText(s.Value, params().get(name))) || "–";
  };
  /** Where the program runs (operating manual 4.1): the "2" programs only in Automatic 2; Hot water auto 1 also in Heating, Reduce and Summer */
  const mode = () =>
    program().endsWith("_2") ? t("time-program.mode2") : program() === "dhw_auto_1" ? t("time-program.modesHotWater1") : t("time-program.mode1");
  const hint = () => {
    if (program().startsWith("hc_auto"))
      return t("time-program.heatingHint", {
        mode: mode(),
        t1: setpoint("room_temp_target_1"),
        t2: setpoint("room_temp_target_2"),
        t3: setpoint("room_temp_target_3"),
        reduced: setpoint("reduce_room_temp"),
      });
    if (program().startsWith("dhw_auto"))
      return t("time-program.hotWaterHint", {
        mode: mode(),
        t1: setpoint("hot_water_temp_target_1"),
        t2: setpoint("hot_water_temp_target_2"),
        t3: setpoint("hot_water_temp_target_3"),
      });
    return t("time-program.circulationHint");
  };
  const label = (name: string) => {
    const param = params().get(name);
    return param ? localized(param.label, language()) : name;
  };

  return (
    <Stack gap={6}>
      <Show when={failures().length}>
        <Alert tone="danger" title={t("time-program.saveFailed", { n: failures().length })}>
          <ul>
            <For each={failures()} keyed={(f) => f.param}>{(f) => <li>{t("time-program.failure", { cycle: label(f().param), message: f().message })}</li>}</For>
          </ul>
        </Alert>
      </Show>
      <WeekSchedule
        label={t("time-program.label")}
        value={shown()}
        onChange={setDraft}
        fixed
        maxCycles={3}
        step={15}
        overnight={false}
        hint={hint()}
        readOnly={status() !== "ready" || saving()}
        status={saving() || status() === "loading" ? "pending" : status() === "noAnswer" ? "error" : undefined}
        error={status() === "noAnswer" ? t("time-program.noAnswer") : undefined}
        onRetry={reread}
        labelAction={
          <Button
            size="sm"
            variant="ghost"
            icon={RotateCcwIcon}
            disabled={status() !== "ready" || saving()}
            onClick={() => setDraft(factoryWeek(program(), (name) => params().get(name)))}
          >
            {t("time-program.factory")}
          </Button>
        }
      />
      <Show when={setpoints().length}>
        <Block title={t("time-program.setpoints")} level={2}>
          <Grid min="300px" gap={4}>
            <For each={setpoints()} keyed={(e) => `${e.device}.${e.param}`}>{(entry) => <ParamCard device={entry().device} name={entry().param} />}</For>
          </Grid>
        </Block>
      </Show>
      <UnsavedChangesBar
        show={pending()}
        onSave={save}
        onReset={discard}
        saving={saving()}
        errorCount={problems() || undefined}
        attention={attention()}
      />
    </Stack>
  );
}
