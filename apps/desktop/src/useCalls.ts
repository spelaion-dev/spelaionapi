import { useCallback, useEffect, useRef, useState } from "react";
import { type CallItem, type CommandError_Serialize as CommandError, commands } from "./bindings";
import { type CallsPage, type CallsReader, callsReader } from "./calls";

export type CallsState = {
  /** `null` until they are read. The last one first. */
  readonly calls: readonly CallItem[] | null;
  /** Whether there are older ones to be read. */
  readonly more: boolean;
  /** Why they could not be read. */
  readonly error: CommandError | null;
  /** Reads the last ones again. The older ones that were read stay. */
  readonly refresh: () => void;
  readonly older: () => void;
};

/** What agents asked for. They are read when this starts, when the window comes back to the front and
 *  when it is asked for: another program writes them, which says nothing to the app. */
export function useCalls(): CallsState {
  const [page, setPage] = useState<CallsPage<CallItem> | null>(null);
  const [error, setError] = useState<CommandError | null>(null);
  const reader = useRef<CallsReader | null>(null);
  useEffect(() => {
    const show = (next: CallsPage<CallItem>) => {
      setError(null);
      setPage(next);
    };
    const own = callsReader(commands.listCalls, show, setError);
    reader.current = own;
    own.refresh();
    window.addEventListener("focus", own.refresh);
    return () => {
      window.removeEventListener("focus", own.refresh);
      own.stop();
    };
  }, []);
  return {
    calls: page?.calls ?? null,
    more: page?.more ?? false,
    error,
    refresh: useCallback(() => reader.current?.refresh(), []),
    older: useCallback(() => reader.current?.older(), []),
  };
}
