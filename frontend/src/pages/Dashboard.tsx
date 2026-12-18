import { Grid, ObjectHeader, PageContent, Stack, useDevice } from "@kiesel-ui/kiesel";
import { Gauge as GaugeIcon } from "lucide";
import { For, Show, createEffect } from "solid-js";
import { CircuitCard } from "../components/dashboard/CircuitCard";
import { CopCard } from "../components/dashboard/CopCard";
import { EnergyCard } from "../components/dashboard/EnergyCard";
import { FlowCard } from "../components/dashboard/FlowCard";
import { HistoryCard } from "../components/dashboard/HistoryCard";
import { HotWaterCard } from "../components/dashboard/HotWaterCard";
import { ModeCard } from "../components/dashboard/ModeCard";
import { CyclesCard } from "../components/dashboard/CyclesCard";
import { ScheduleCard } from "../components/dashboard/ScheduleCard";
import { StatusCard } from "../components/dashboard/StatusCard";
import { TodayCard } from "../components/dashboard/TodayCard";
import { useLive } from "../components/dashboard/live";
import { useMixers } from "../contexts/mixers";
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
  // the heating circuits: HC1, and HC(k+1) of every mixer k the bus scan found
  const mixers = useMixers();
  const live = useLive();
  /** A meter is configured: its values come under the device "meter" */
  const metered = () => live.entry("meter", "power") !== undefined;
  const circuits = () => [1, ...mixers().map((mixer) => mixer + 1)];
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
          <Show when={metered()}>
            <CopCard />
          </Show>
          <CyclesCard metered={metered()} />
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
