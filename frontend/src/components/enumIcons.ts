import { CalendarClock, CirclePause, Droplet, Flame, Hand, type IconNode, Moon, PartyPopper, Plane, Power, Snowflake, Sun, ThermometerSnowflake } from "lucide";

/**
 * The icons data/enums.csv names, by their lucide name – only these are in
 * the bundle; a test checks that the CSV names no other
 */
export const ENUM_ICONS: Record<string, IconNode> = {
  "calendar-clock": CalendarClock,
  "circle-pause": CirclePause,
  droplet: Droplet,
  flame: Flame,
  hand: Hand,
  moon: Moon,
  "party-popper": PartyPopper,
  plane: Plane,
  power: Power,
  snowflake: Snowflake,
  sun: Sun,
  "thermometer-snowflake": ThermometerSnowflake,
};
