import { BarChart, Block, type Column, Grid, Stat, Table, Text, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { createMemo } from "solid-js";
import { useParamState } from "../contexts/params";
import { language, t } from "../i18n";
import type { ParamValue } from "../schema";

/** The heat the heat pump gave and the electrical energy it took, per month */
const HEAT = "energy_hp_total";
const ELECTRICAL = "energy_electrical";

type Month = {
  month: number;
  heat: number | undefined;
  electrical: number | undefined;
  cop: number | undefined;
};

/** A plain number of a param's value – undefined while it isn't known */
function numberOf(value: ParamValue | undefined): number | undefined {
  if (typeof value !== "object" || !value.Value) return undefined;
  const inner = Object.values(value.Value)[0];
  return typeof inner === "number" ? inner : undefined;
}

const ratio = (heat: number | undefined, electrical: number | undefined) =>
  heat !== undefined && electrical !== undefined && electrical > 0 ? heat / electrical : undefined;

/**
 * The coefficient of performance per month: the heat pump's energy divided by
 * the electrical energy. A month's energy is two params, the high and low
 * 16 bits of its kWh.
 */
export function CopView(props: { device: string }): JSX.Element {
  const state = useParamState();
  const locale = useLocale();

  const energy = (name: string, month: number) => {
    const values = state.devices[props.device];
    const mm = String(month).padStart(2, "0");
    const low = numberOf(values?.[`${name}_${mm}_low`]);
    const high = numberOf(values?.[`${name}_${mm}_high`]);
    // the two words of one 32-bit value (the low one arrives as a signed I16)
    return low === undefined || high === undefined ? undefined : high * 65536 + (low & 0xffff);
  };

  const months = createMemo((): Month[] =>
    Array.from({ length: 12 }, (_, i) => {
      const heat = energy(HEAT, i + 1);
      const electrical = energy(ELECTRICAL, i + 1);
      return { month: i + 1, heat, electrical, cop: ratio(heat, electrical) };
    }),
  );
  const known = () => months().filter((m) => m.cop !== undefined);
  const total = (key: "heat" | "electrical") => known().reduce((sum, m) => sum + (m[key] ?? 0), 0);
  const yearCop = () => ratio(total("heat"), total("electrical"));

  const monthName = (month: number, style: "long" | "short") =>
    new Intl.DateTimeFormat(language(), { month: style }).format(new Date(2000, month - 1, 1));
  const cop = (value: number | undefined) =>
    value === undefined ? "–" : locale.number(value, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const kwh = (value: number | undefined) => (value === undefined ? "–" : t("units.kilowattHour", { value: locale.number(value) }));

  const columns = (): Column<Month>[] => [
    { key: "month", header: t("cop.month"), cell: (m) => monthName(m.month, "long"), footer: () => <Text weight="bold">{t("cop.year")}</Text> },
    { key: "heat", header: t("cop.heat"), align: "end", cell: (m) => kwh(m.heat), footer: () => kwh(total("heat")) },
    { key: "electrical", header: t("cop.electrical"), align: "end", cell: (m) => kwh(m.electrical), footer: () => kwh(total("electrical")) },
    { key: "cop", header: t("cop.cop"), align: "end", cell: (m) => cop(m.cop), footer: () => <Text weight="bold">{cop(yearCop())}</Text> },
  ];

  return (
    <>
      <Grid min="220px" gap={3}>
        <Stat label={t("cop.yearCop")} value={cop(yearCop())} />
        <Stat label={t("cop.heat")} value={kwh(total("heat"))} />
        <Stat label={t("cop.electrical")} value={kwh(total("electrical"))} />
      </Grid>
      <Block title={t("cop.byMonth")} level={2}>
        <BarChart
          label={t("cop.byMonth")}
          orientation="columns"
          items={months().map((m) => ({ key: m.month, label: monthName(m.month, "short"), value: m.cop }))}
          format={(value) => cop(value)}
        />
        <Table label={t("cop.byMonth")} columns={columns()} rows={months()} rowKey={(m) => String(m.month)} density="compact" />
      </Block>
    </>
  );
}
