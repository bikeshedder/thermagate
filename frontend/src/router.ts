import { createRouter } from "@solidjs/router";
import { BusScan } from "./pages/BusScan";
import { CanMonitor } from "./pages/CanMonitor";
import { Dashboard } from "./pages/Dashboard";
import { NotFound } from "./pages/NotFound";
import { Pages } from "./pages/Pages";
import { Params } from "./pages/Params";
import { Sensors } from "./pages/Sensors";

export const Router = createRouter({
  routes: [
    { path: "/", component: Dashboard },
    // one route per device for its overview and every page under it: it stays mounted between them
    { path: ["/heat-pump", "/heat-pump/*pagePath"], component: Pages },
    { path: ["/:mixer", "/:mixer/*pagePath"], matchFilters: { mixer: /^mixer-\d+$/ }, component: Pages },
    { path: "/can-monitor", component: CanMonitor },
    { path: "/params", component: Params },
    { path: "/bus-scan", component: BusScan },
    { path: "/sensors", component: Sensors },
    { path: "*404", component: NotFound },
  ],
});
