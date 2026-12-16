import type { JSX } from "@solidjs/web";
import { createContext, createStore, onCleanup, useContext } from "solid-js";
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
    setState((draft) => {
      draft.devices = res.data;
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
    setState((draft) => {
      (draft.devices[device.name!] ??= {})[param.name || `Other(${param.id})`] = value;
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
