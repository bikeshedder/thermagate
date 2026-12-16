import { ObjectHeader, PageContent, Stack } from "@kiesel-ui/kiesel";
import { Gauge as GaugeIcon } from "lucide";
import { createEffect } from "solid-js";
import { ModeCard } from "../components/dashboard/ModeCard";
import { StatusCard } from "../components/dashboard/StatusCard";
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
        </Stack>
      </PageContent>
    </>
  );
}
