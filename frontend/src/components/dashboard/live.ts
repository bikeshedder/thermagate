import { createSignal, onSettled } from "solid-js";
import { useParamState } from "../../contexts/params";
import type { ParamValue, Value } from "../../schema";

/** A value's number – undefined while it isn't known (Dec comes as text) */
export function numberOf(value: Value | undefined): number | undefined {
  if (!value) return undefined;
  if ("Dec" in value) return Number(value.Dec);
  const inner = Object.values(value)[0];
  return typeof inner === "number" ? inner : undefined;
}

/** An enum value's code ("Heating") – undefined while it isn't known */
export function codeOf(value: Value | undefined): string | undefined {
  if (!value) return undefined;
  if ("Enum8" in value) return value.Enum8[1] ?? undefined;
  if ("Enum16" in value) return value.Enum16[1] ?? undefined;
  return undefined;
}

/** The latest values of the params, by device key ("hg1", "derived") and name */
export function useLive() {
  const state = useParamState();
  const entry = (device: string, param: string): ParamValue | undefined => state.devices[device]?.[param];
  const value = (device: string, param: string): Value | undefined => {
    const e = entry(device, param);
    return typeof e === "object" ? (e.Value ?? undefined) : undefined;
  };
  return {
    entry,
    value,
    number: (device: string, param: string) => numberOf(value(device, param)),
    code: (device: string, param: string) => codeOf(value(device, param)),
    bool: (device: string, param: string) => {
      const v = value(device, param);
      return v && "Bool" in v ? (v.Bool ?? undefined) : undefined;
    },
  };
}

/** The time in unix seconds, ticking every `seconds` */
export function useNow(seconds = 30) {
  const [time, setTime] = createSignal(Math.floor(Date.now() / 1000));
  onSettled(() => {
    const timer = setInterval(() => setTime(Math.floor(Date.now() / 1000)), seconds * 1000);
    return () => clearInterval(timer);
  });
  return time;
}

/** Whether the window is narrower than `px` – a phone */
export function useNarrow(px = 640) {
  const query = matchMedia(`(max-width: ${px - 1}px)`);
  const [narrow, setNarrow] = createSignal(query.matches);
  onSettled(() => {
    const onChange = () => setNarrow(query.matches);
    query.addEventListener("change", onChange);
    return () => query.removeEventListener("change", onChange);
  });
  return narrow;
}
