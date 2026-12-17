import { type Command, CommandPalette } from "@kiesel-ui/kiesel";
import { useNavigate } from "@solidjs/router";
import {
  Activity as ActivityIcon,
  House as HouseIcon,
  Radar as RadarIcon,
  SlidersHorizontal as SlidersHorizontalIcon,
  TableProperties as TablePropertiesIcon,
  Thermometer as ThermometerIcon,
} from "lucide";
import { createMemo } from "solid-js";
import { localized, useCatalog } from "../contexts/catalog";
import { useSectionPages, useSections } from "../contexts/mixers";
import { language, t } from "../i18n";
import { deviceName, pageIcon, pageName } from "../names";
import { sectionName } from "../sectionName";
import { type Section, pageHref } from "../sections";

/** A page's place: its section and ancestors' names ("Mixer 1 › Time Program") */
function trail(section: Section, path: string): string {
  const segments = path.split("/").slice(0, -1);
  return [sectionName(section), ...segments.map((_, i) => pageName(segments.slice(0, i + 1).join("/")))].join(" › ");
}

/** Where a param's card sits on its page: the id of the card, the hash of the link */
export function paramAnchor(device: string, param: string): string {
  return `param-${device}.${param}`;
}

/** The param tables on screen: a jump points at the row that shows its param */
type JumpTarget = { has: (key: string) => boolean; highlight: (key: string) => void };
const targets = new Set<JumpTarget>();

/** A table of params takes part in jumps while it is on screen – returns its removal */
export function addJumpTarget(target: JumpTarget): () => void {
  targets.add(target);
  return () => targets.delete(target);
}

/** Point at a param ("hg1.outside_temp"): the table showing it brings it into view, highlighted */
export function pointAt(key: string) {
  for (const target of targets) if (target.has(key)) return target.highlight(key);
}

/** The param a link's hash names ("#param-hg1.outside_temp" → "hg1.outside_temp") */
export function paramOfAnchor(anchor: string): string | undefined {
  return anchor.startsWith("param-") ? anchor.slice("param-".length) : undefined;
}

/**
 * Each jump is a navigation of its own, stamped with its time (state.jump): a
 * page points at it once – not again when Back or Forward returns to it, nor
 * after a reload (older than the page)
 */
let handledJump = Date.now();

/** Whether a navigation's jump is new – and from now on handled */
export function takeJump(jump: unknown): boolean {
  if (typeof jump !== "number" || jump <= handledJump) return false;
  handledJump = jump;
  return true;
}

/**
 * Jump to a page, a param or a tool by name. A param listed on a page opens
 * that page at its card (the first page that lists it); one on no page opens
 * the parameters table searched for it.
 */
export function JumpPalette(props: { open: boolean; onClose: () => void }) {
  const { catalog, params } = useCatalog();
  const sections = useSections();
  const sectionPages = useSectionPages();
  const navigate = useNavigate();
  const go = (href: string) => () => navigate(href, { state: { jump: Date.now() } });

  const commands = createMemo((): Command[] => {
    const lang = language();
    const pagesGroup = t("app.jump.pages");
    const paramsGroup = t("app.jump.params");
    const all = sections().flatMap((section) => sectionPages(section).map((page) => ({ section, page })));
    const pages: Command[] = all.map(({ section, page }) => ({
      id: `page:${pageHref(section, page.path)}`,
      label: page.path ? pageName(page.path) : t("app.nav.overview"),
      description: trail(section, page.path),
      icon: page.path ? pageIcon(page.path) : HouseIcon,
      group: pagesGroup,
      keywords: [...page.path.split("/"), sectionName(section)],
      onSelect: go(pageHref(section, page.path)),
    }));

    const listed = new Set<string>();
    const onPages: Command[] = [];
    for (const { section, page } of all) {
      for (const { device, param } of page.params ?? []) {
        const key = `${device}.${param}`;
        if (listed.has(key)) continue;
        listed.add(key);
        listed.add(param);
        const known = params().get(param);
        const label = (known && localized(known.label, lang)) || param;
        onPages.push({
          id: `param:${key}`,
          label,
          description: [param, deviceName(device), page.path ? pageName(page.path) : sectionName(section)].join(" · "),
          icon: SlidersHorizontalIcon,
          group: paramsGroup,
          keywords: [param, device],
          onSelect: go(`${pageHref(section, page.path)}#${paramAnchor(device, param)}`),
        });
      }
    }
    const elsewhere: Command[] = catalog()
      .params.filter((param) => !listed.has(param.name))
      .map((param) => ({
        id: `param:${param.name}`,
        label: localized(param.label, lang) || param.name,
        description: `${param.name} · ${t("app.nav.params")}`,
        icon: TablePropertiesIcon,
        group: paramsGroup,
        keywords: [param.name],
        onSelect: go(`/params?q=${encodeURIComponent(param.name)}`),
      }));

    const toolsGroup = t("app.nav.tools");
    const tools: Command[] = [
      { id: "tool:params", label: t("app.nav.params"), icon: TablePropertiesIcon, group: toolsGroup, onSelect: go("/params") },
      { id: "tool:can-monitor", label: t("app.nav.canMonitor"), icon: ActivityIcon, group: toolsGroup, onSelect: go("/can-monitor") },
      { id: "tool:bus-scan", label: t("app.nav.busScan"), icon: RadarIcon, group: toolsGroup, onSelect: go("/bus-scan") },
      ...(catalog().sensors.length > 0
        ? [{ id: "tool:sensors", label: t("app.nav.sensors"), icon: ThermometerIcon, group: toolsGroup, onSelect: go("/sensors") }]
        : []),
    ];
    return [...pages, ...tools, ...onPages, ...elsewhere];
  });

  return <CommandPalette open={props.open} onClose={props.onClose} commands={commands()} placeholder={t("app.jump.placeholder")} />;
}
