import { Card, DescriptionList, Meter, Stack, Tag, useLocale } from "@kiesel-ui/kiesel";
import type { JSX } from "@solidjs/web";
import { Droplet as DropletIcon } from "lucide";
import { Loading, createMemo } from "solid-js";
import { t } from "../../i18n";
import { useLive, useNow } from "./live";
import { HOUR, fetchSeries } from "./stats";

/** The highest hot water target the controller takes */
const MAX_TARGET = 70;

/**
 * How fast the tank cools (K per second, negative) over the last hours: from
 * the warmest point to now, if that is at least half an hour – undefined if
 * it doesn't cool
 */
function coolingRate(points: [number, number][]): number | undefined {
  if (points.length < 2) return undefined;
  let peak = 0;
  points.forEach((p, i) => p[1] >= points[peak][1] && (peak = i));
  const [t0, v0] = points[peak];
  const [t1, v1] = points[points.length - 1];
  if (t1 - t0 < HOUR / 2 || v1 >= v0) return undefined;
  return (v1 - v0) / (t1 - t0);
}

/** The tank: its temperature against the target, and when it heats up next */
export function HotWaterCard(): JSX.Element {
  const live = useLive();
  const locale = useLocale();
  const time = useNow(300);
  const history = createMemo(async () => {
    const to = time();
    const series = await fetchSeries("hg1", ["hot_water_temp_current"], to - 4 * HOUR, to).catch(() => []);
    return series?.[0]?.points.map((p): [number, number] => [p[0], p[1]]) ?? [];
  });

  const current = () => live.number("hg1", "hot_water_temp_current");
  const target = () => live.number("hg1", "hot_water_temp_target");
  const hysteresis = () => live.number("hg1", "hot_water_hysteresis");
  const threshold = () => (target() === undefined || hysteresis() === undefined ? undefined : target()! - hysteresis()!);
  const active = () => live.bool("hg1", "hot_water_active");

  const n = (value: number | undefined) => (value === undefined ? "–" : locale.number(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 }));
  const celsius = (value: number | undefined) => t("units.celsius", { value: n(value) });

  const nextReheat = () => {
    if (active()) return t("dashboard.hotWater.now");
    const below = threshold();
    const now = current();
    if (below === undefined || now === undefined) return "–";
    if (now <= below) return t("dashboard.hotWater.due");
    const rate = coolingRate(history());
    if (rate === undefined) return t("dashboard.hotWater.notSoon");
    const seconds = (below - now) / rate;
    if (seconds > 2 * 24 * HOUR) return t("dashboard.hotWater.notSoon");
    return t("dashboard.hotWater.inAbout", { time: locale.timeSpan(Math.max(60, Math.round(seconds / 600) * 600), 1) });
  };

  const items = () => [
    { label: t("dashboard.hotWater.target"), value: celsius(target()) },
    { label: t("dashboard.hotWater.reheatBelow"), value: celsius(threshold()) },
    { label: t("dashboard.hotWater.nextReheat"), value: <Loading fallback="–">{nextReheat()}</Loading> },
  ];

  return (
    <Card
      title={t("dashboard.hotWater.title")}
      icon={DropletIcon}
      level={2}
      actions={
        active() ? (
          <Tag tone="info" dot>
            {t("dashboard.hotWater.heating")}
          </Tag>
        ) : undefined
      }
    >
      <Stack gap={4}>
        <Meter
          size="lg"
          label={t("dashboard.hotWater.current")}
          value={current() ?? 0}
          max={MAX_TARGET}
          valueText={celsius(current())}
          target={target()}
          targetText={celsius(target())}
          tone="info"
        />
        <DescriptionList items={items()} />
      </Stack>
    </Card>
  );
}
