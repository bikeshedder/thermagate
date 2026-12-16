import { useSocket } from "../contexts/socket";
import { t } from "../i18n";

/** The gateway's answer to a write */
type WriteReply = "ok" | { error: string };

const ERROR = {
  notWritable: "write.error.notWritable",
  invalid: "write.error.invalid",
  outOfRange: "write.error.outOfRange",
  notAStep: "write.error.notAStep",
  unknownOption: "write.error.unknownOption",
  rejected: "write.error.rejected",
  noAnswer: "write.error.noAnswer",
  busy: "write.error.busy",
  shutdown: "write.error.shutdown",
} as const;

/** How long the gateway gets to write and read back */
const WRITE_TIMEOUT = 15_000;

/**
 * Writes a param's value (as text, the way the gateway reads it) and waits
 * until the gateway read it back; rejects with an Error whose message says
 * what went wrong, in the interface language
 */
export function useWrite(): (device: string, param: string, value: string) => Promise<void> {
  const { socket, connected } = useSocket();
  return async (device, param, value) => {
    if (!connected()) throw new Error(t("write.error.disconnected"));
    let reply: WriteReply;
    try {
      reply = await socket.timeout(WRITE_TIMEOUT).emitWithAck("write", { device, param, value });
    } catch {
      throw new Error(t("write.error.timeout"));
    }
    if (reply !== "ok") {
      const key = ERROR[reply.error as keyof typeof ERROR];
      throw new Error(key ? t(key) : reply.error);
    }
  };
}
