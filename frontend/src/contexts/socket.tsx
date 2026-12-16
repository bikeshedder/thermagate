import { io, type Socket } from "socket.io-client";
import type { JSX } from "@solidjs/web";
import { type Accessor, createContext, createSignal, onCleanup, useContext } from "solid-js";
import { CONFIG } from "../config";

export type Connection = {
  socket: Socket;
  /** The socket is connected to the gateway */
  connected: Accessor<boolean>;
};

const SocketContext = createContext<Connection>();

export function SocketProvider(props: { children: JSX.Element }) {
  const socket = io(CONFIG.WEBSOCKET_URL);
  const [connected, setConnected] = createSignal(socket.connected);
  socket.on("connect", () => setConnected(true));
  socket.on("disconnect", () => setConnected(false));
  onCleanup(() => socket.close());
  return <SocketContext value={{ socket, connected }}>{props.children}</SocketContext>;
}

export function useSocket(): Connection {
  const connection = useContext(SocketContext);
  if (!connection) throw new Error("useSocket() outside of a SocketProvider");
  return connection;
}
