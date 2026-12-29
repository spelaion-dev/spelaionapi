import { useCallback, useEffect, useRef, useState } from "react";
import { type CommandError_Serialize as CommandError, commands, events, type HistoryProblemItem, type KeepForItem, type ListedItem, type SoughtItem } from "./bindings";

/** What is typed is looked for once it rests: a letter more would look again through all. */
const SOUGHT_AFTER_MS = 100;

/** A saved request, by its id and what it is called. */
export type SavedRequest = { readonly id: string; readonly name: string };

export type HistoryState = {
  /** `null` until it is read. The last one first. */
  readonly sends: readonly ListedItem[] | null;
  /** What was typed to be looked for. */
  readonly text: string;
  readonly setText: (text: string) => void;
  /** The one whose sends are the only ones shown. */
  readonly of: SavedRequest | null;
  /** Shows all that `of` sent, or with `null` that of all of them. */
  readonly showOnly: (of: SavedRequest | null) => void;
  /** Whether `sends` are only some, the ones that were looked for. */
  readonly isSought: boolean;
  /** Whether `sends` are of what is looked for now, and not of what was before. */
  readonly isCurrent: boolean;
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

type Page = { readonly sends: readonly ListedItem[]; readonly more: boolean; readonly oldNotDeleted: HistoryProblemItem | null; readonly of: SoughtItem };

/** The history, read while it is `shown`, and again each time that a send ends or that `keepFor`,
 *  for how long the sends are kept, is another. */
export function useHistory(shown: boolean, keepFor: KeepForItem): HistoryState {
  const [page, setPage] = useState<Page | null>(null);
  const [error, setError] = useState<CommandError | null>(null);
  const [notDeleted, setNotDeleted] = useState<CommandError | null>(null);
  const [notKept, setNotKept] = useState<HistoryProblemItem | null>(null);
  const [text, setText] = useState("");
  const [of, setOf] = useState<SavedRequest | null>(null);
  const [sought, setSought] = useState<SoughtItem>({ text: "", request: null });
  /** Counts what is asked, so that an answer that comes late changes nothing. */
  const asked = useRef(0);
  /** Reads the last ones, or the ones before `before`, which go after the ones that are there. */
  const read = useCallback(async (before: number | null) => {
    asked.current += 1;
    const turn = asked.current;
    const result = await commands.listHistory(sought, before);
    if (turn !== asked.current) return;
    if (result.status === "error") {
      setError(result.error);
      return;
    }
    setError(null);
    const { sends, more, oldNotDeleted } = result.data;
    setPage((now) => ({ sends: before === null || now === null ? sends : [...now.sends, ...sends], more, oldNotDeleted, of: sought }));
  }, [sought]);
  useEffect(() => {
    const later = setTimeout(() => setSought((now) => (now.text === text ? now : { ...now, text })), SOUGHT_AFTER_MS);
    return () => clearTimeout(later);
  }, [text]);
  /** What a listener that lives as long as the window, or an answer that comes later, goes by. */
  const latest = useRef({ shown, read });
  latest.current = { shown, read };
  useEffect(() => {
    if (shown) void read(null);
  }, [shown, read, keepFor]);
  useEffect(() => {
    const listening = events.historyChanged.listen(({ payload }) => {
      const { change } = payload;
      switch (change.kind) {
        case "kept":
          setNotKept(null);
          break;
        case "notKept":
          setNotKept(change.problem);
          return;
        // Who deleted it reads it again.
        case "deleted":
          return;
        case "oldDeleted":
          break;
        default: {
          const unknown: never = change;
          return unknown;
        }
      }
      if (latest.current.shown) void latest.current.read(null);
    });
    return () => {
      void listening.then((stop) => stop());
    };
  }, []);
  const remove = async (command: () => Promise<{ readonly status: "ok" } | { readonly status: "error"; readonly error: CommandError }>) => {
    const result = await command();
    setNotDeleted(result.status === "error" ? result.error : null);
    // Though it failed: a part may be gone.
    await latest.current.read(null);
  };
  const last = page?.sends[page.sends.length - 1];
  return {
    text,
    setText,
    of,
    showOnly: (next) => {
      setOf(next);
      // Of another one, what was typed for the one before is not looked for.
      const typed = next === null ? text : "";
      setText(typed);
      setSought({ text: typed, request: next?.id ?? null });
    },
    isSought: page !== null && (page.of.request !== null || page.of.text.trim() !== ""),
    isCurrent: page?.of === sought && sought.text === text,
    sends: page?.sends ?? null,
    more: page?.more ?? false,
    error,
    notDeleted: notDeleted ?? (shown && page?.oldNotDeleted ? { kind: "history", problem: page.oldNotDeleted } : null),
    notKept,
    older: () => {
      if (last !== undefined && page?.of === sought) void read(last.id);
    },
    remove: (id) => void remove(() => commands.deletePast(id)),
    clear: () => void remove(() => commands.clearHistory()),
  };
}
