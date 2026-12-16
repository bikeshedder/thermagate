import { Alert, Block, Calendar, Grid, Stack, Text, UnsavedChangesBar, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { For, Show, createSignal } from "solid-js";
import type { CatalogPage } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { useSocket } from "../contexts/socket";
import { t } from "../i18n";
import { ParamCard } from "./ParamCard";
import { useLeaveGuard } from "./leaveGuard";
import { spanOf, spanParams, spanProgramOf, spanState, spanWrites } from "./dateSpan";
import { useWrite } from "./write";

const pad = (n: number) => String(n).padStart(2, "0");
const today = () => {
  const d = new Date();
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};

/**
 * The Holiday and Public holiday programs: a span of days chosen in a
 * calendar, saved together – only the date parts that changed are written.
 */
export function DateSpanView(props: { page: CatalogPage }): JSX.Element {
  const state = useParamState();
  const { socket } = useSocket();
  const locale = useLocale();
  const write = useWrite();

  const program = () => spanProgramOf((props.page.params ?? []).map((p) => p.param)) ?? "";
  const device = () => props.page.params?.find((p) => p.param.startsWith(`${program()}_`))?.device ?? "";
  const parts = () => new Set(spanParams(program()));
  const others = () => (props.page.params ?? []).filter((p) => !parts().has(p.param));
  const value = (name: string) => state.devices[device()]?.[name];
  const current = () => spanOf(program(), value);
  const status = () => spanState(program(), value);

  const [draft, setDraft] = createSignal<{ start: string; end: string }>();
  const [month, setMonth] = createSignal<string>();
  const [saving, setSaving] = createSignal(false);
  const [failures, setFailures] = createSignal<string[]>([]);
  const shown = () => draft() ?? current() ?? undefined;
  const changes = () => {
    const d = draft();
    return d ? spanWrites(program(), value, d) : [];
  };
  const pending = () => changes().length > 0;
  const attention = useLeaveGuard(pending);

  const save = async () => {
    if (saving()) return;
    setSaving(true);
    setFailures([]);
    const failed: string[] = [];
    // one after another: the first day's parts, then the last day's
    for (const change of changes()) {
      try {
        await write(device(), change.param, change.value);
      } catch (e) {
        failed.push(e instanceof Error ? e.message : String(e));
      }
    }
    setSaving(false);
    setFailures(failed);
    if (!failed.length) setDraft(undefined);
  };
  const discard = () => {
    setDraft(undefined);
    setFailures([]);
  };

  const holiday = () => program() === "holiday";
  const spanText = () => {
    const s = shown();
    return s ? t("date-span.span", { start: locale.date(s.start), end: locale.date(s.end) }) : t("date-span.none");
  };

  return (
    <Stack gap={6}>
      <Show when={failures().length}>
        <Alert tone="danger" title={t("date-span.saveFailed")}>
          <ul>
            <For each={[...new Set(failures())]}>{(message) => <li>{message}</li>}</For>
          </ul>
        </Alert>
      </Show>
      <Block title={holiday() ? t("date-span.holiday") : t("date-span.publicHoliday")} subtitle={spanText()} level={2}>
        <Stack gap={3}>
          <Text tone="muted">{holiday() ? t("date-span.holidayAbout") : t("date-span.publicHolidayAbout")}</Text>
          <Calendar
            range
            label={holiday() ? t("date-span.holiday") : t("date-span.publicHoliday")}
            value={shown()}
            // nothing to choose while the days are read or written
            onChange={status() === "ready" && !saving() ? (v) => setDraft({ start: v.start, end: v.end }) : undefined}
            months={2}
            min={today()}
            month={month() ?? shown()?.start.slice(0, 7)}
            onMonthChange={setMonth}
            status={saving() || status() === "loading" ? "pending" : status() === "noAnswer" ? "error" : undefined}
            onRetry={() => socket.emit("read", { params: props.page.params ?? [] })}
          />
        </Stack>
      </Block>
      <Show when={others().length}>
        <Block title={t("time-program.setpoints")} level={2}>
          <Grid min="300px" gap={4}>
            <For each={others()} keyed={(e) => `${e.device}.${e.param}`}>{(entry) => <ParamCard device={entry().device} name={entry().param} />}</For>
          </Grid>
        </Block>
      </Show>
      <UnsavedChangesBar show={pending()} onSave={save} onReset={discard} saving={saving()} attention={attention()} />
    </Stack>
  );
}
