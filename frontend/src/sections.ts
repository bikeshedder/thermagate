/**
 * The device menus come in sections: the heat pump's, and one per external
 * mixer. Mixers are numbered as in the RoCon menu: Mixer k is HC(k+1)/HCM(k+1),
 * so the first external mixer, HC2/HCM2, is Mixer 1.
 */

/** The heat pump's menus, or mixer k's */
export type Section = { kind: "heatPump" } | { kind: "mixer"; mixer: number };

export const HEAT_PUMP: Section = { kind: "heatPump" };

/** A page of a section, as the catalog lists it */
export type SectionPage = {
  path: string;
  view?: string;
  params?: { device: string; param: string }[];
};

/** The URL a section starts at: /heat-pump, /mixer-1 */
export function sectionPrefix(section: Section): string {
  return section.kind === "heatPump" ? "/heat-pump" : `/mixer-${section.mixer}`;
}

/** The URL of a section's page: /heat-pump/settings/system; "" is the section's overview */
export function pageHref(section: Section, path: string): string {
  return path ? `${sectionPrefix(section)}/${path}` : sectionPrefix(section);
}

/** The path without slashes at either end ("" is the overview) */
export function normalizePath(path: string | undefined): string {
  return (path ?? "").replace(/^\/+|\/+$/g, "");
}

/** The section and page a URL shows – undefined outside the device menus */
export function parseLocation(pathname: string): { section: Section; path: string } | undefined {
  const match = /^\/(heat-pump|mixer-(\d+))(\/.*)?$/.exec(pathname);
  if (!match) return undefined;
  const section: Section = match[2] ? { kind: "mixer", mixer: Number(match[2]) } : HEAT_PUMP;
  return { section, path: normalizePath(match[3]) };
}

/** The devices of mixer k: its heating circuit and its mixer module */
export function mixerDevices(mixer: number): { hc: string; hcm: string } {
  return { hc: `hc${mixer + 1}`, hcm: `hcm${mixer + 1}` };
}

/** The mixer a heating circuit or mixer module device stands for: hc2 → 1, hcm3 → 2; undefined for HC1/HCM1 and others */
export function mixerOfDevice(device: string): number | undefined {
  const match = /^hcm?(\d+)$/i.exec(device);
  const n = match ? Number(match[1]) : 0;
  return n >= 2 ? n - 1 : undefined;
}

/** A mixer template page with mixer k's devices: hc → hc(k+1), hcm → hcm(k+1) */
export function expandPage<P extends SectionPage>(page: P, mixer: number): P {
  if (!page.params) return page;
  const devices = mixerDevices(mixer);
  return {
    ...page,
    params: page.params.map((p) => (p.device === "hc" || p.device === "hcm" ? { ...p, device: devices[p.device] } : p)),
  };
}

/** The path of a page's parent – "" for a top-level page */
export function parentPath(path: string): string {
  return path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : "";
}

/** path is page or lies below it */
export function isWithin(path: string | undefined, page: string): boolean {
  return path !== undefined && (path === page || path.startsWith(`${page}/`));
}

/** Two sections are the same */
export function sameSection(a: Section | undefined, b: Section | undefined): boolean {
  if (!a || !b) return false;
  return a.kind === b.kind && (a.kind === "heatPump" || a.mixer === (b as { mixer: number }).mixer);
}
