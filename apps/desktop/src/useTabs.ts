import { useCallback, useRef, useState } from "react";
import type { Tabs } from "./drafts";

export type TabsState = {
  /** As they were last drawn. */
  readonly tabs: Tabs;
  /** As they are: a command that answers may find them changed since. */
  readonly now: () => Tabs;
  readonly change: (change: (now: Tabs) => Tabs) => void;
};

/** The open tabs, which start as `initial`. A change is there at once for whoever asks `now`, before it is drawn. */
export function useTabs(initial: () => Tabs): TabsState {
  const [tabs, draw] = useState<Tabs>(initial);
  const latest = useRef(tabs);
  const now = useCallback(() => latest.current, []);
  const change = useCallback((make: (now: Tabs) => Tabs) => {
    latest.current = make(latest.current);
    draw(latest.current);
  }, []);
  return { tabs, now, change };
}
