import { useCallback, useEffect, useRef, useState } from "react";
import { type CommandError_Serialize as CommandError, commands, events, type HistoryProblemItem, type ListedItem } from "./bindings";

export type HistoryState = {
  /** `null` until it is read. The last one first. */
  readonly sends: readonly ListedItem[] | null;
  /** Whether there are older ones to be read. */
  readonly more: boolean;
  /** Why it could not be read. */
  readonly error: CommandError | null;
  /** Why what was asked to be deleted is still there. It is said wherever the person is: it can be
   *  asked for without seeing the history. */
  readonly notDeleted: CommandError | null;
  /** Why the last send that ended is not there. */
  readonly notKept: HistoryProblemItem | null;
  readonly older: () => void;
  readonly remove: (id: number) => void;
  readonly clear: () => void;
};

type Page = { readonly sends: readonly ListedItem[]; readonly more: boolean };

/** The history, read while it is `shown` and again each time that a send ends. */
export function useHistory(shown: boolean): HistoryState {
  const [page, setPage] = useState<Page | null>(null);
  const [error, setError] = useState<CommandError | null>(null);
  const [notDeleted, setNotDeleted] = useState<CommandError | null>(null);
  const [notKept, setNotKept] = useState<HistoryProblemItem | null>(null);
  /** Counts what is asked, so that an answer that comes late changes nothing. */
  const asked = useRef(0);
  /** Reads the last ones, or the ones before `before`, which go after the ones that are there. */
  const read = useCallback(async (before: number | null) => {
    asked.current += 1;
    const turn = asked.current;
    const result = await commands.listHistory(before);
    if (turn !== asked.current) return;
    if (result.status === "error") {
      setError(result.error);
      return;
    }
    setError(null);
    const { sends, more } = result.data;
    setPage((now) => ({ sends: before === null || now === null ? sends : [...now.sends, ...sends], more }));
  }, []);
  const isShown = useRef(shown);
  isShown.current = shown;
  useEffect(() => {
    if (shown) void read(null);
  }, [shown, read]);
  useEffect(() => {
    const listening = events.historyChanged.listen(({ payload }) => {
      setNotKept(payload.problem);
      if (isShown.current) void read(null);
    });
    return () => {
      void listening.then((stop) => stop());
    };
  }, [read]);
  const remove = async (command: () => Promise<{ readonly status: "ok" } | { readonly status: "error"; readonly error: CommandError }>) => {
    const result = await command();
    setNotDeleted(result.status === "error" ? result.error : null);
    if (result.status === "ok") await read(null);
  };
  const last = page?.sends[page.sends.length - 1];
  return {
    sends: page?.sends ?? null,
    more: page?.more ?? false,
    error,
    notDeleted,
    notKept,
    older: () => {
      if (last !== undefined) void read(last.id);
    },
    remove: (id) => void remove(() => commands.deletePast(id)),
    clear: () => void remove(() => commands.clearHistory()),
  };
}
