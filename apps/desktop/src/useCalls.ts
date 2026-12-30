import { useCallback, useEffect, useRef, useState } from "react";
import { type CallItem, type CommandError_Serialize as CommandError, commands } from "./bindings";
import { type CallsPage, readAgain } from "./calls";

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
  /** Counts what is asked, so that an answer that comes late changes nothing. */
  const asked = useRef(0);
  const read = useCallback(async (before: number | null) => {
    asked.current += 1;
    const turn = asked.current;
    const result = await commands.listCalls(before);
    if (turn !== asked.current) return;
    if (result.status === "error") {
      setError(result.error);
      return;
    }
    setError(null);
    const { calls, more } = result.data;
    setPage((now) => (before === null || now === null ? readAgain({ calls, more }, now) : { calls: [...now.calls, ...calls], more }));
  }, []);
  useEffect(() => {
    const refresh = () => void read(null);
    refresh();
    window.addEventListener("focus", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      asked.current += 1;
    };
  }, [read]);
  const last = page?.calls[page.calls.length - 1];
  return {
    calls: page?.calls ?? null,
    more: page?.more ?? false,
    error,
    refresh: useCallback(() => void read(null), [read]),
    older: () => {
      if (last !== undefined) void read(last.id);
    },
  };
}
