import { useCallback, useRef, useState } from "react";
import { type ChangedItem_Serialize as ChangedItem, commands } from "./bindings";
import { closed, closedItems, reopened } from "./drafts";
import type { TabsState } from "./useTabs";

/** The tabs that are closed, which the core remembers without what may be secret. */
export function useClosedTabs({ now, change }: TabsState, changed: readonly ChangedItem[]) {
  const [canReopen, setCanReopen] = useState(false);
  const files = useRef(changed);
  files.current = changed;
  /** One thing at a time: opening one again waits for the one that is being closed. */
  const last = useRef<Promise<void>>(Promise.resolve());
  const then = useCallback((work: () => Promise<void>) => (last.current = last.current.then(work, work)), []);

  /** Closes the tabs `ids`. It is remembered first: the core knows what a file said while a tab
   *  shows it. */
  const close = useCallback(
    (ids: readonly number[]) =>
      then(async () => {
        const items = closedItems(now(), ids, files.current);
        if (items.length > 0) {
          const result = await commands.closeTabs(items);
          if (result.status === "ok") setCanReopen(true);
        }
        change((tabs) => closed(tabs, ids));
      }),
    [now, change, then],
  );

  /** Opens again the last one that was closed. */
  const reopen = useCallback(
    () =>
      then(async () => {
        const result = await commands.reopenTab();
        if (result.status === "error") return;
        const back = result.data;
        setCanReopen(back?.more ?? false);
        if (back !== null) change((tabs) => reopened(tabs, back));
      }),
    [change, then],
  );

  return { canReopen, close, reopen };
}
