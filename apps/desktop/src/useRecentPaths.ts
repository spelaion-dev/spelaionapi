// The paths that a request was asked before, which the core keeps with it: here are the ones of
// a tab, whose request may not be saved yet.
import { useCallback, useEffect, useRef, useState } from "react";
import { commands, type KeptAsItem, type RecentPathItem } from "./bindings";

export type RecentPaths = {
  /** The pinned ones first, and then the last one that was used. */
  readonly known: readonly RecentPathItem[];
  readonly keep: (path: string, keptAs: KeptAsItem) => void;
};

/** `request` is the saved one of the tab, and `wanted` whether it has an answer to look in. */
export function useRecentPaths(request: string | null, wanted: boolean): RecentPaths {
  const [known, setKnown] = useState<readonly RecentPathItem[]>([]);
  const latest = useRef({ request, known });
  latest.current = { request, known };
  useEffect(() => {
    if (request === null || !wanted) return;
    let gone = false;
    void commands.recentPaths(request).then((result) => {
      // One that was saved now has none yet: the tab's go with it when one is kept.
      if (!gone && result.status === "ok" && result.data.length > 0) setKnown(result.data);
    });
    return () => {
      gone = true;
    };
  }, [request, wanted]);
  const keep = useCallback(async (path: string, keptAs: KeptAsItem) => {
    const { request, known } = latest.current;
    const result = await commands.keepPath(request, [...known], path, keptAs);
    // They are only offered: one that could not be kept is not in the way of the answer.
    if (result.status === "ok") setKnown(result.data);
  }, []);
  return { known, keep: (path, keptAs) => void keep(path, keptAs) };
}
