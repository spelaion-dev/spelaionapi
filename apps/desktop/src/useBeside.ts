// What the saved request of a tab sent before and after what the tab has in sight, as the history
// has it.
import { useCallback, useEffect, useRef, useState } from "react";
import { type BesideItem_Serialize as BesideItem, commands, events, type PastId } from "./bindings";
import { type SendView, underWay } from "./sends";

const NONE: BesideItem = { older: null, newer: null };

export type BesideState = BesideItem & {
  /** What the history knows a send of this tab by, once it is there. */
  readonly idOf: (send: number | null) => PastId | null;
  /** Reads it now, and not as it was when it was drawn. */
  readonly read: () => Promise<BesideItem>;
};

/** `request` is the saved one of the tab. */
export function useBeside(request: string | null, view: SendView): BesideState {
  const [beside, setBeside] = useState<BesideItem>(NONE);
  /** Counts the times that the history changed. */
  const [change, setChange] = useState(0);
  const kept = useRef(new Map<number, PastId>());
  useEffect(() => {
    const listening = events.historyChanged.listen(({ payload }) => {
      if (payload.change.kind === "kept") kept.current.set(payload.change.send, payload.change.id);
      setChange((times) => times + 1);
    });
    return () => {
      void listening.then((stop) => stop());
    };
  }, []);
  const idOf = useCallback((send: number | null) => (send === null ? null : (kept.current.get(send) ?? null)), []);
  const isUnderWay = underWay(view);
  const shown = view.kind === "sent" ? (view.past?.id ?? idOf(view.send)) : null;
  /** An example is before and after nothing. */
  const isExample = view.kind === "sent" && view.example !== undefined;
  const read = useCallback(async () => {
    if (request === null || isExample) return NONE;
    const result = await commands.besidePast(request, shown);
    return result.status === "ok" ? result.data : NONE;
  }, [request, shown, isExample]);
  useEffect(() => {
    if (isUnderWay) return;
    let gone = false;
    void read().then((found) => {
      if (!gone) setBeside(found);
    });
    return () => {
      gone = true;
    };
  }, [read, isUnderWay, change]);
  return { ...beside, idOf, read };
}
