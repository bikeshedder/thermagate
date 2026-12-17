import {
  AppShell,
  BrandMark,
  Breadcrumbs,
  type Crumb,
  LanguageSwitcher,
  Loadable,
  SearchTrigger,
  Sidebar,
  SidebarItem,
  SidebarSection,
  Skeleton,
  Tag,
  ThemeSwitch,
  Topbar,
  createAppearance,
} from "@kiesel-ui/kiesel";
import { useLocation } from "@solidjs/router";
import type { JSX } from "@solidjs/web";
import {
  Activity as ActivityIcon,
  Gauge as GaugeIcon,
  House as HouseIcon,
  Radar as RadarIcon,
  TableProperties as TablePropertiesIcon,
  Thermometer as ThermometerIcon,
} from "lucide";
import { For, Loading, createMemo, createSignal, onSettled } from "solid-js";
import { JumpPalette } from "./components/JumpPalette";
import { CatalogProvider, useCatalog } from "./contexts/catalog";
import { ParamStateProvider } from "./contexts/params";
import { SocketProvider, useSocket } from "./contexts/socket";
import { i18n, language, setLanguage, t } from "./i18n";
import { isWithin, mixerNumber, normalizePath, pageIcon, pageName, parentPath, sectionRoot } from "./names";

/** The page below /pages/ the location shows ("" the device menus' overview) – undefined elsewhere */
function currentPage(pathname: string): string | undefined {
  if (pathname !== "/pages" && !pathname.startsWith("/pages/")) return undefined;
  return normalizePath(pathname.slice("/pages".length));
}

/** The root layout: the providers and the application's frame around the routes */
export function App(props: { children: JSX.Element }) {
  return (
    <SocketProvider>
      <CatalogProvider>
        <ParamStateProvider>
          <Shell>{props.children}</Shell>
        </ParamStateProvider>
      </CatalogProvider>
    </SocketProvider>
  );
}

function Shell(props: { children: JSX.Element }) {
  const { reload } = useCatalog();
  const { connected } = useSocket();
  const location = useLocation();
  const look = createAppearance();
  const [mobileNav, setMobileNav] = createSignal(false);
  const [collapsed, setCollapsed] = createSignal(false);
  const [jumping, setJumping] = createSignal(false);
  // Ctrl+K / ⌘K opens the jump palette from anywhere
  onSettled(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setJumping(true);
      }
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  });

  const crumbs = createMemo((): Crumb[] => {
    const pathname = location.pathname;
    if (pathname === "/") return [{ label: t("dashboard.title"), icon: GaugeIcon }];
    if (pathname === "/can-monitor") return [{ label: t("app.nav.canMonitor"), icon: ActivityIcon }];
    if (pathname === "/params") return [{ label: t("app.nav.params"), icon: TablePropertiesIcon }];
    if (pathname === "/bus-scan") return [{ label: t("app.nav.busScan"), icon: RadarIcon }];
    const page = currentPage(pathname);
    if (page === undefined) return [];
    const segments = page ? page.split("/") : [];
    const crumbs = segments.map((_, i) => {
      const path = segments.slice(0, i + 1).join("/");
      return { label: pageName(path), href: i < segments.length - 1 ? `/pages/${path}` : undefined };
    });
    // a mixer's pages start with the mixer; the heat pump's with the heat pump and its overview
    if (sectionRoot(page) !== "") return crumbs;
    if (!page) return [{ label: t("app.nav.heatPump"), icon: HouseIcon }, { label: t("app.nav.pages") }];
    return [{ label: t("app.nav.heatPump"), icon: HouseIcon, href: "/pages" }, ...crumbs];
  });

  return (
    <AppShell
      fill={location.pathname === "/can-monitor"}
      sidebar={<Nav collapsed={collapsed()} current={currentPage(location.pathname)} pathname={location.pathname} />}
      mobileNav={<Nav embedded current={currentPage(location.pathname)} pathname={location.pathname} onNavigate={() => setMobileNav(false)} />}
      mobileNavOpen={mobileNav()}
      onMobileNavClose={() => setMobileNav(false)}
      topbar={
        <Topbar
          onMenu={() => setMobileNav(true)}
          onToggleSidebar={() => setCollapsed(!collapsed())}
          sidebarOpen={!collapsed()}
          actions={
            <>
              <SearchTrigger label={t("app.jump.label")} shortcut="Mod+K" onClick={() => setJumping(true)} />
              <Tag tone={connected() ? "success" : "danger"} dot>
                {connected() ? t("app.connection.connected") : t("app.connection.disconnected")}
              </Tag>
            </>
          }
          wideActions={
            <>
              <LanguageSwitcher languages={i18n.languages} value={language()} onChange={setLanguage} />
              <ThemeSwitch theme={look.theme()} onChange={(mode) => look.update({ mode })} />
            </>
          }
        >
          <Breadcrumbs items={crumbs()} fit />
        </Topbar>
      }
    >
      <Loadable label={t("app.catalog.loading")} errorTitle={t("app.catalog.error")} onRetry={reload} size="lg" fill>
        {props.children}
        <JumpPalette open={jumping()} onClose={() => setJumping(false)} />
      </Loadable>
    </AppShell>
  );
}

/**
 * The navigation: the heat pump's pages as the catalog has them – the areas,
 * the pages of the open one – then the tools.
 */
function Nav(props: { current: string | undefined; pathname: string; collapsed?: boolean; embedded?: boolean; onNavigate?: () => void }) {
  const { catalog } = useCatalog();
  const mixers = createMemo(() => catalog().pages.filter((page) => mixerNumber(page.path) !== undefined));
  const navigated = () => props.onNavigate?.();
  return (
    <Sidebar
      label={t("app.nav.label")}
      collapsed={props.collapsed}
      embedded={props.embedded}
      header={<BrandMark logo={ThermometerIcon} label="Thermagate" href="/" />}
    >
      <SidebarSection>
        <SidebarItem label={t("dashboard.title")} icon={GaugeIcon} href="/" active={props.pathname === "/"} onClick={navigated} />
      </SidebarSection>
      <SidebarSection title={t("app.nav.heatPump")}>
        <SidebarItem label={t("app.nav.pages")} icon={HouseIcon} href="/pages" active={props.current === ""} onClick={navigated} />
        <Loading fallback={<Skeleton lines={6} />}>
          <SectionPages root="" current={props.current} onNavigate={navigated} />
        </Loading>
      </SidebarSection>
      <Loading>
        <For each={mixers()} keyed={(m) => m.path}>
          {(mixer) => (
            <SidebarSection title={t("app.nav.mixer", { n: mixerNumber(mixer().path) ?? 0 })}>
              <SidebarItem
                label={t("app.nav.overview")}
                icon={HouseIcon}
                href={`/pages/${mixer().path}`}
                active={props.current === mixer().path}
                onClick={navigated}
              />
              <SectionPages root={mixer().path} current={props.current} onNavigate={navigated} />
            </SidebarSection>
          )}
        </For>
      </Loading>
      <SidebarSection title={t("app.nav.tools")}>
        <SidebarItem label={t("app.nav.params")} icon={TablePropertiesIcon} href="/params" active={props.pathname === "/params"} onClick={navigated} />
        <SidebarItem
          label={t("app.nav.canMonitor")}
          icon={ActivityIcon}
          href="/can-monitor"
          active={props.pathname === "/can-monitor"}
          onClick={navigated}
        />
        <SidebarItem label={t("app.nav.busScan")} icon={RadarIcon} href="/bus-scan" active={props.pathname === "/bus-scan"} onClick={navigated} />
      </SidebarSection>
    </Sidebar>
  );
}

/** A section's pages: its areas, with the pages of the open one */
function SectionPages(props: { root: string; current: string | undefined; onNavigate: () => void }) {
  const { catalog } = useCatalog();
  const children = (path: string) =>
    catalog().pages.filter((page) => page.path !== "" && page.path !== path && parentPath(page.path) === path && sectionRoot(page.path) === props.root);
  return (
    <For each={children(props.root)} keyed={(a) => a.path}>
      {(area) => (
        <SidebarItem
          label={pageName(area().path)}
          icon={pageIcon(area().path)}
          href={`/pages/${area().path}`}
          active={props.current === area().path}
          ancestor={props.current !== area().path && isWithin(props.current, area().path)}
          expanded={isWithin(props.current, area().path)}
          onClick={props.onNavigate}
        >
          <For each={children(area().path)} keyed={(p) => p.path}>
            {(page) => (
              <SidebarItem
                nested
                label={pageName(page().path)}
                icon={pageIcon(page().path)}
                href={`/pages/${page().path}`}
                active={props.current === page().path}
                ancestor={props.current !== page().path && isWithin(props.current, page().path)}
                onClick={props.onNavigate}
              />
            )}
          </For>
        </SidebarItem>
      )}
    </For>
  );
}
