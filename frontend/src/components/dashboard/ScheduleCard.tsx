import { Button, Card, SegmentedControl, Select, Stack, WeekSchedule, useDevice } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { CalendarClock as CalendarClockIcon, Pencil as PencilIcon } from "lucide";
import { createEffect, createMemo, createSignal } from "solid-js";
import { useSocket } from "../../contexts/socket";
import { t } from "../../i18n";
import { cycleParams, programState, weekOf } from "../timeProgram";
import { HEAT_PUMP, pageHref } from "../../sections";
import { useLive, useNow } from "./live";

/** A program to show: its device, its param prefix, the page that edits it */
type Program = { key: string; label: string; device: string; program: string; page: string };

/**
 * The time programs the controller follows now: in Automatic 2 the second set,
 * otherwise the first – a week each, today's time marked
 */
export function ScheduleCard(props: { circuits: number[] }): JSX.Element {
  const live = useLive();
  const device = useDevice();
  const { socket, connected } = useSocket();
  const time = useNow(60);
  const set = () => (live.code("hg1", "operating_mode") === "Auto2" ? 2 : 1);

  const programs = createMemo((): Program[] => [
    ...props.circuits.map((n) => ({
      key: `hc${n}`,
      label: t("dashboard.schedule.circuit", { n }),
      device: `hc${n}`,
      program: `hc_auto_${set()}`,
      page: pageHref(n === 1 ? HEAT_PUMP : { kind: "mixer", mixer: n - 1 }, `time-program/heating-circuit-auto-${set()}`),
    })),
    {
      key: "dhw",
      label: t("dashboard.schedule.hotWater"),
      device: "hg1",
      program: `dhw_auto_${set()}`,
      page: pageHref(HEAT_PUMP, `time-program/hot-water-auto-${set()}`),
    },
    { key: "circulation", label: t("dashboard.schedule.circulation"), device: "hg1", program: "circulation", page: pageHref(HEAT_PUMP, "time-program/circulation") },
  ]);
  const [chosen, setChosen] = createSignal("hc1");
  const current = () => programs().find((p) => p.key === chosen()) ?? programs()[0];

  // the cycles are settings, read every hour: the one shown is read now if it is older
  createEffect(
    () => connected() && current(),
    (program) => {
      if (program) socket.emit("read", { params: cycleParams(program.program).map((param) => ({ device: program.device, param })) });
    },
  );

  const value = (name: string) => live.entry(current().device, name);
  const week = () => weekOf(current().program, value);
  const status = () => programState(current().program, value);
  const options = () => programs().map((p) => ({ value: p.key, label: p.label }));

  return (
    <Card
      title={t("dashboard.schedule.title")}
      subtitle={t("dashboard.schedule.set", { n: set() })}
      icon={CalendarClockIcon}
      level={2}
      actions={
        <Button.Link href={current().page} icon={PencilIcon} variant="ghost">
          {t("dashboard.schedule.edit")}
        </Button.Link>
      }
    >
      <Stack gap={4}>
        {device.narrow() ? (
          <Select label={t("dashboard.schedule.program")} hideLabel options={options()} value={chosen()} onChange={setChosen} block />
        ) : (
          <SegmentedControl label={t("dashboard.schedule.program")} hideLabel options={options()} value={chosen()} onChange={setChosen} />
        )}
        <WeekSchedule
          label={current().label}
          hideLabel
          value={week()}
          variant="overview"
          fixed
          overnight={false}
          maxCycles={3}
          firstDay={1}
          now={time() * 1000}
          status={status() === "loading" ? "pending" : status() === "noAnswer" ? "error" : undefined}
          error={status() === "noAnswer" ? t("time-program.noAnswer") : undefined}
        />
      </Stack>
    </Card>
  );
}
