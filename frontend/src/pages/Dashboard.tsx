import { Grid, ObjectHeader, PageContent, Stack, useDevice } from "@kiesel-ui/kiesel";
import { Gauge as GaugeIcon } from "lucide";
import { For, createEffect } from "solid-js";
import { CircuitCard } from "../components/dashboard/CircuitCard";
import { EnergyCard } from "../components/dashboard/EnergyCard";
import { FlowCard } from "../components/dashboard/FlowCard";
import { HistoryCard } from "../components/dashboard/HistoryCard";
import { HotWaterCard } from "../components/dashboard/HotWaterCard";
import { ModeCard } from "../components/dashboard/ModeCard";
import { ScheduleCard } from "../components/dashboard/ScheduleCard";
import { StatusCard } from "../components/dashboard/StatusCard";
import { TodayCard } from "../components/dashboard/TodayCard";
import { useParamState } from "../contexts/params";
import { useSocket } from "../contexts/socket";
import { t } from "../i18n";

/** Settings the dashboard shows, read when it opens (the values are read all the time) */
const SETTINGS = [
  { device: "hg1", param: "hot_water_hysteresis" },
  { device: "hg1", param: "water_pressure_min" },
  { device: "hg1", param: "water_pressure_max" },
];

/** Everything that matters at a glance: what the heat pump does, what it did today, and the knobs used most */
export function Dashboard() {
  const { socket, connected } = useSocket();
  const device = useDevice();
  const state = useParamState();
  // the heating circuits with values: HC1, and the mixers found on the bus
  const circuits = () =>
    Object.keys(state.devices)
      .map((key) => /^hc(\d+)$/.exec(key))
      .filter((m): m is RegExpExecArray => !!m && state.devices[m[0]]?.feed_temp_hc_target !== undefined)
      .map((m) => Number(m[1]))
      .sort((a, b) => a - b);
  createEffect(
    () => connected(),
    (on) => {
      if (on) socket.emit("read", { params: SETTINGS });
    },
  );
  return (
    <>
      <ObjectHeader icon={GaugeIcon} title={t("dashboard.title")} />
      <PageContent>
        <Stack gap={5}>
          <StatusCard />
          <ModeCard />
          <Grid columns={device.narrow() ? 1 : [2, 1]} gap={5}>
            <FlowCard />
            <TodayCard />
          </Grid>
          <HistoryCard />
          <Grid min="340px" fit gap={5}>
            <HotWaterCard />
            <For each={circuits()}>{(n) => <CircuitCard number={n} />}</For>
          </Grid>
          <Grid columns={device.narrow() ? 1 : [3, 2]} gap={5}>
            <ScheduleCard circuits={circuits()} />
            <EnergyCard />
          </Grid>
        </Stack>
      </PageContent>
    </>
  );
}
