import type { JSX } from "@solidjs/web";
import { type Accessor, createContext, createMemo, refresh, useContext } from "solid-js";
import { apiUrl } from "../config";

export type Unit = "C" | "K" | "W" | "Wh" | "kW" | "kWh" | "l/h" | "bar" | "h" | "%" | "A" | "min" | "s";

export type MultilingualString = {
  de: string;
  en: string;
};

type NumberType = {
  default: number | null;
  unit: Unit | null;
  min: number | null;
  max: number | null;
  /** The steps a value goes in (from min) */
  step: number | null;
};

type EnumType = {
  default: EnumVariant | null;
  variants: EnumVariant[];
};

export type EnumVariant = {
  value: number;
  code: string;
  label: MultilingualString;
  /** What the variant does, in one line (data/enums.csv) */
  description?: MultilingualString;
  /** A lucide icon name, kebab-case – see components/enumOptions.ts */
  icon?: string;
};

type ClockTime = { hour: number; minute: number };

export type CatalogParam = {
  id: number;
  name: string;
  label: MultilingualString;
  read: boolean;
  write: boolean;
  type:
    | { Bool: { default: boolean | null } }
    | { I8: NumberType }
    | { I16: NumberType }
    | { U16: NumberType }
    | {
        Dec: {
          default: string | null;
          unit: Unit | null;
          scale: number;
          min: string | null;
          max: string | null;
          step: string | null;
        };
      }
    | { Enum8: EnumType }
    | { Enum16: EnumType }
    | { Time: { default: ClockTime | null } }
    | { TimeRange: { default: { start: ClockTime; end: ClockTime } | null } };
};

export type CatalogPage = {
  path: string;
  /** A view of its own that computes from the params ("cop") */
  view?: string;
  params?: {
    device: string;
    param: string;
  }[];
};

/** An external sensor (`[[sensor]]`): its live value is `sensor/<id>` */
export type SensorInfo = { id: string; name: string | null; offset: number };

export type Catalog = {
  params: CatalogParam[];
  sensors: SensorInfo[];
  /** `[[heat_meter]]`: the heat meter from an external feed/return pair, with its own heat and COPs */
  heatMeter: { id: string; name: string | null; feed: string; return: string } | null;
  /** The device menus: the heat pump's, and the template every external mixer gets (devices `hc` and `hcm`) */
  pages: { heatPump: CatalogPage[]; mixer: CatalogPage[] };
};

export type CatalogContextValue = {
  /** The catalog – async: read it below a Loadable */
  catalog: Accessor<Catalog>;
  /** The catalog's params by name */
  params: Accessor<Map<string, CatalogParam>>;
  /** Asks the gateway again – the Try again of a failed load */
  reload: () => void;
};

const CatalogContext = createContext<CatalogContextValue>();

async function fetchCatalog(): Promise<Catalog> {
  const response = await fetch(apiUrl("catalog"));
  if (!response.ok) throw new Error(`${response.status} ${response.statusText}`);
  return response.json();
}

export function CatalogProvider(props: { children: JSX.Element }) {
  const catalog = createMemo(fetchCatalog);
  const params = createMemo(() => new Map(catalog().params.map((param) => [param.name, param])));
  return <CatalogContext value={{ catalog, params, reload: () => refresh(catalog) }}>{props.children}</CatalogContext>;
}

export function useCatalog(): CatalogContextValue {
  const catalog = useContext(CatalogContext);
  if (!catalog) throw new Error("useCatalog() outside of a CatalogProvider");
  return catalog;
}

/** A catalog text in the interface language – German for German, English otherwise */
export function localized(text: MultilingualString, language: string): string {
  return (language.startsWith("de") ? text.de : text.en) || text.en || text.de;
}

/** The unit of a numeric param, if it has one */
export function unitOf(param: CatalogParam | undefined): Unit | null {
  if (!param) return null;
  const type = param.type;
  if ("I8" in type) return type.I8.unit;
  if ("I16" in type) return type.I16.unit;
  if ("U16" in type) return type.U16.unit;
  if ("Dec" in type) return type.Dec.unit;
  return null;
}

/** The variants of an enum param */
export function variantsOf(param: CatalogParam | undefined): EnumVariant[] {
  if (!param) return [];
  if ("Enum8" in param.type) return param.type.Enum8.variants;
  if ("Enum16" in param.type) return param.type.Enum16.variants;
  return [];
}
