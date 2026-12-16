import type { JSX } from "@solidjs/web";
import { createContext, createStore, onCleanup, reconcile, useContext } from "solid-js";
import { type ParamValue, ParamMessage, ParamsMessage } from "../schema";
import { useSocket } from "./socket";

export type ParamState = {
  /** The latest value of every param, by device key and param name */
  devices: Record<string, Record<string, ParamValue>>;
};

const ParamStateContext = createContext<ParamState>();

export function ParamStateProvider(props: { children: JSX.Element }) {
  const { socket } = useSocket();
  const [state, setState] = createStore<ParamState>({ devices: {} });
  // the gateway sends every value once the socket connects ("params"), then each change ("param")
  const onParams = (raw: unknown) => {
    const res = ParamsMessage.safeParse(raw);
    if (!res.success) {
      console.warn("Unsupported params message:", raw, res.error);
      return;
    }
    // merged into what's there (a reconnect): only the values that moved notify their readers
    setState((draft) => {
      reconcile(res.data, "id")(draft.devices);
    });
  };
  const onParam = (raw: unknown) => {
    const res = ParamMessage.safeParse(raw);
    if (!res.success) {
      console.warn("Unsupported param message:", raw, res.error);
      return;
    }
    const { device, param, value } = res.data;
    // the backend sends the canonical lower-case device key
    if (!device.name || device.name === "other") return;
    const name = param.name || `Other(${param.id})`;
    setState((draft) => {
      const values = (draft.devices[device.name!] ??= {});
      const old = values[name];
      // a value read again: merged, so a new `at` with the same value notifies only the age's readers
      if (typeof old === "object" && typeof value === "object") {
        // the two raw bytes changed in place: a fresh array would notify every reader each time
        const raw = old.raw;
        reconcile({ ...value, raw }, "id")(old);
        value.raw.forEach((byte, i) => raw[i] !== byte && (raw[i] = byte));
      } else values[name] = value;
    });
  };
  socket.on("params", onParams);
  socket.on("param", onParam);
  onCleanup(() => {
    socket.off("params", onParams);
    socket.off("param", onParam);
  });
  return <ParamStateContext value={state}>{props.children}</ParamStateContext>;
}

export function useParamState(): ParamState {
  const state = useContext(ParamStateContext);
  if (!state) throw new Error("useParamState() outside of a ParamStateProvider");
  return state;
}
