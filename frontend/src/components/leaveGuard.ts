import { useBeforeLeave } from "@solidjs/router";
import { createSignal, onCleanup } from "solid-js";

/**
 * Keeps the reader on a page while it has unsaved changes: navigating away is
 * refused – they save or reset first – and the returned count goes up, for
 * UnsavedChangesBar's `attention` to shake the bar. A reload or closing the
 * tab gets the browser's own warning.
 */
export function useLeaveGuard(pending: () => boolean): () => number {
  const [attention, setAttention] = createSignal(0);
  useBeforeLeave((e) => {
    if (e.defaultPrevented || !pending()) return;
    e.preventDefault();
    setAttention((n) => n + 1);
  });
  const warn = (e: BeforeUnloadEvent) => {
    if (!pending()) return;
    e.preventDefault();
    e.returnValue = "";
  };
  addEventListener("beforeunload", warn);
  onCleanup(() => removeEventListener("beforeunload", warn));
  return attention;
}
