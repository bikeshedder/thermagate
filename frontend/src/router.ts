import { createRouter } from "@solidjs/router";
import { BusScan } from "./pages/BusScan";
import { CanMonitor } from "./pages/CanMonitor";
import { Dashboard } from "./pages/Dashboard";
import { NotFound } from "./pages/NotFound";
import { Pages } from "./pages/Pages";
import { Params } from "./pages/Params";

export const Router = createRouter({
  routes: [
    { path: "/", component: Dashboard },
    // one route for the device menus' overview and every page under it: it stays mounted between them
    { path: ["/pages", "/pages/*pagePath"], component: Pages },
    { path: "/can-monitor", component: CanMonitor },
    { path: "/params", component: Params },
    { path: "/bus-scan", component: BusScan },
    { path: "*404", component: NotFound },
  ],
});
