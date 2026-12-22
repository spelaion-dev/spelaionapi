import { useCallback, useEffect, useRef } from "react";
import { type ChangedItem_Serialize as ChangedItem, commands } from "./bindings";
import { type Draft, openTabItems } from "./drafts";
import { CLOSES_IN, Keeper, within } from "./keeping";
import type { TabsState } from "./useTabs";

/** A tab that will not come back whole: the names of what it has and may be secret. */
export type Forgotten = { readonly tab: Draft; readonly names: readonly string[] };

/** Keeps the open tabs while they change. What it gives keeps them at once, and says what of them
 *  would be lost if the app ended; `null` when they could not be kept. */
export function useKeeping({ tabs, now }: TabsState, changed: readonly ChangedItem[], keeps: boolean): () => Promise<readonly Forgotten[] | null> {
  const files = useRef(changed);
  files.current = changed;
  const keeper = useRef<Keeper<readonly Forgotten[] | null> | null>(null);
  keeper.current ??= new Keeper(async () => {
    if (!keeps) return null;
    const kept = now();
    const result = await commands.keepTabs(openTabItems(kept, files.current));
    if (result.status === "error") return null;
    return kept.tabs.flatMap((tab, at) => {
      const names = result.data[at] ?? [];
      return names.length > 0 ? [{ tab, names }] : [];
    });
  });
  useEffect(() => keeper.current?.changed(), [tabs, changed]);
  return useCallback(async () => (keeper.current === null ? null : within(keeper.current.now(), CLOSES_IN)), []);
}
