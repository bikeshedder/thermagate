import type { JSX } from "@solidjs/web";
import { type Accessor, createContext, createMemo, createSignal, onCleanup, useContext } from "solid-js";
import { apiUrl } from "../config";
import { ScanState } from "../schema";
import { type Section, type SectionPage, expandPage, mixerOfDevice } from "../sections";
import { useCatalog } from "./catalog";
import { useSocket } from "./socket";

type MixersContextValue = {
  /** The external mixers the bus scan found, by their number in the RoCon menu (HC2 → 1), ascending */
  mixers: Accessor<number[]>;
  /** The bus scan's state has come: until then a mixer's pages aren't known */
  ready: Accessor<boolean>;
};

const MixersContext = createContext<MixersContextValue>();

/**
 * The external mixers: the HCn/HCMn (n ≥ 2) the bus scan found, or found
 * before and kept. Without any, there are no mixer menus.
 */
export function MixersProvider(props: { children: JSX.Element }) {
  const { socket } = useSocket();
  const [state, setState] = createSignal<ScanState>();
  const update = (raw: unknown) => {
    const res = ScanState.safeParse(raw);
    if (res.success) setState(res.data);
    else console.warn("Unsupported bus scan state:", raw, res.error);
  };
  socket.on("bus_scan", update);
  onCleanup(() => socket.off("bus_scan", update));
  fetch(apiUrl("bus_scan"))
    .then((response) => (response.ok ? response.json() : undefined))
    .then((raw) => raw && update(raw))
    .catch((e) => console.warn("Can't load the bus scan:", e));

  const mixers = createMemo(() => {
    const found = new Set<number>();
    for (const d of state()?.devices ?? []) {
      const mixer = mixerOfDevice(d.device.name);
      if (mixer !== undefined && (d.status === "found" || d.status === "lost")) found.add(mixer);
    }
    return [...found].sort((a, b) => a - b);
  });
  return <MixersContext value={{ mixers, ready: () => state() !== undefined }}>{props.children}</MixersContext>;
}

export function useMixers(): Accessor<number[]> {
  const value = useContext(MixersContext);
  if (!value) throw new Error("useMixers() outside of a MixersProvider");
  return value.mixers;
}

/** Whether the mixers are known yet */
export function useMixersReady(): Accessor<boolean> {
  const value = useContext(MixersContext);
  if (!value) throw new Error("useMixersReady() outside of a MixersProvider");
  return value.ready;
}

/** Every section of the device menus: the heat pump, then each mixer found */
export function useSections(): Accessor<Section[]> {
  const mixers = useMixers();
  return () => [{ kind: "heatPump" }, ...mixers().map((mixer): Section => ({ kind: "mixer", mixer }))];
}

/** A section's pages, with a mixer's own devices – none for a mixer that wasn't found */
export function useSectionPages(): (section: Section) => SectionPage[] {
  const { catalog } = useCatalog();
  const mixers = useMixers();
  return (section) => {
    if (section.kind === "heatPump") return catalog().pages.heatPump;
    if (!mixers().includes(section.mixer)) return [];
    return catalog().pages.mixer.map((page) => expandPage(page, section.mixer));
  };
}
