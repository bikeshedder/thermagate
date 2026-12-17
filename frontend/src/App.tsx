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
import { For, Loading, Show, createMemo, createSignal, onSettled } from "solid-js";
import { JumpPalette } from "./components/JumpPalette";
import { CatalogProvider, useCatalog } from "./contexts/catalog";
import { ParamStateProvider } from "./contexts/params";
import { SocketProvider, useSocket } from "./contexts/socket";
import { i18n, language, setLanguage, t } from "./i18n";
import { MixersProvider, useSectionPages, useSections } from "./contexts/mixers";
import { pageIcon, pageName } from "./names";
import { sectionName } from "./sectionName";
import { type Section, isWithin, pageHref, parentPath, parseLocation, sameSection } from "./sections";

/** The root layout: the providers and the application's frame around the routes */
export function App(props: { children: JSX.Element }) {
  return (
    <SocketProvider>
      <CatalogProvider>
        <ParamStateProvider>
          <MixersProvider>
            <Shell>{props.children}</Shell>
          </MixersProvider>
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
    if (pathname === "/sensors") return [{ label: t("app.nav.sensors"), icon: ThermometerIcon }];
    const at = parseLocation(pathname);
    if (!at) return [];
    // the section, then the path's pages: Heat pump › Settings › System, Mixer 1 › Heating
    const segments = at.path ? at.path.split("/") : [];
    const pages = segments.map((_, i) => {
      const path = segments.slice(0, i + 1).join("/");
      return { label: pageName(path), href: i < segments.length - 1 ? pageHref(at.section, path) : undefined };
    });
    const section = { label: sectionName(at.section), icon: HouseIcon, href: pageHref(at.section, "") };
    if (!at.path) return [{ ...section, href: undefined }, { label: t("app.nav.overview") }];
    return [section, ...pages];
  });

  return (
    <AppShell
      fill={location.pathname === "/can-monitor"}
      sidebar={<Nav collapsed={collapsed()} pathname={location.pathname} />}
      mobileNav={<Nav embedded pathname={location.pathname} onNavigate={() => setMobileNav(false)} />}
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
 * The navigation: the dashboard, the device menus – the heat pump's, then
 * each mixer's: the areas, the pages of the open one – then the tools.
 */
function Nav(props: { pathname: string; collapsed?: boolean; embedded?: boolean; onNavigate?: () => void }) {
  const sections = useSections();
  const at = () => parseLocation(props.pathname);
  const { catalog } = useCatalog();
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
      <Loading fallback={<Skeleton lines={6} />}>
        <For each={sections()} keyed={(s) => pageHref(s, "")}>
          {(section) => {
            const current = () => (sameSection(at()?.section, section()) ? at()?.path : undefined);
            return (
              <SidebarSection title={sectionName(section())}>
                <SidebarItem
                  label={t("app.nav.overview")}
                  icon={HouseIcon}
                  href={pageHref(section(), "")}
                  active={current() === ""}
                  onClick={navigated}
                />
                <SectionPages section={section()} current={current()} onNavigate={navigated} />
              </SidebarSection>
            );
          }}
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
        <Loading fallback={null}>
          <Show when={catalog().sensors.length > 0}>
            <SidebarItem label={t("app.nav.sensors")} icon={ThermometerIcon} href="/sensors" active={props.pathname === "/sensors"} onClick={navigated} />
          </Show>
        </Loading>
      </SidebarSection>
    </Sidebar>
  );
}

/** A section's pages: its areas, with the pages of the open one */
function SectionPages(props: { section: Section; current: string | undefined; onNavigate: () => void }) {
  const sectionPages = useSectionPages();
  const children = (path: string) => sectionPages(props.section).filter((page) => page.path !== "" && page.path !== path && parentPath(page.path) === path);
  return (
    <For each={children("")} keyed={(a) => a.path}>
      {(area) => (
        <SidebarItem
          label={pageName(area().path)}
          icon={pageIcon(area().path)}
          href={pageHref(props.section, area().path)}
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
                href={pageHref(props.section, page().path)}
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
