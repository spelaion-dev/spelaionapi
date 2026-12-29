import { useEffect, useRef } from "react";
import type { ChangedItem_Serialize as ChangedItem } from "./bindings";
import { type Draft, waitingToSave } from "./drafts";
import type { TabsState } from "./useTabs";

/** How long after the person stops writing a request is saved, in milliseconds. */
const SAVES_IN = 1000;

/** While `isOn`, saves on its own what is written in the tabs of saved requests, with `save`. What
 *  could not be saved is not tried again until something else is written in it. */
export function useAutoSave({ tabs, now }: TabsState, changed: readonly ChangedItem[], isOn: boolean, save: (id: number) => Promise<unknown>): void {
  const saving = useRef(save);
  saving.current = save;
  const tried = useRef(new WeakSet<Draft>());
  useEffect(() => {
    if (!isOn) return;
    const timer = setTimeout(async () => {
      for (const tab of waitingToSave(now(), changed)) {
        if (tried.current.has(tab)) continue;
        tried.current.add(tab);
        await saving.current(tab.id);
      }
    }, SAVES_IN);
    return () => clearTimeout(timer);
  }, [tabs, changed, isOn, now]);
}
