import { useCallback, useEffect, useRef, useState } from "react";
import { commands, type CommandError_Serialize as CommandError, type FindInItem as FindIn, type HitsItem_Serialize as Hits, type TargetItem } from "./bindings";

/** What was found, and for what. */
export type Found = { readonly text: string; readonly lookIn: FindIn; readonly hits: Hits };

/** What was used is told to the core one at a time, in order, and nothing is looked for until it
 *  knows: what was just chosen is the first one the next time, however soon that is. */
let marked: Promise<unknown> = Promise.resolve();

/** The person uses `target` now. */
export function markUsed(target: TargetItem): void {
  const mark = () => commands.markUsed(target);
  marked = marked.then(mark, mark);
}

/** What the core finds as `text` is written; `lookIn` is `null` while nothing is looked for. The
 *  last answer stays until the next one comes, and `once` waits for the one to what is written
 *  now: what is chosen at once is never of an older text. */
export function useFinder(text: string, lookIn: FindIn | null) {
  const [found, setFound] = useState<Found | null>(null);
  const [problem, setProblem] = useState<CommandError | null>(null);
  const turn = useRef(0);
  const ready = useRef<ReturnType<typeof commands.openFinder> | null>(null);
  const waiting = useRef<((found: Found) => void) | null>(null);
  /** The answer to what is written now, from when it comes: it is drawn a moment later. */
  const come = useRef<Found | null>(null);

  useEffect(() => {
    const mine = (turn.current += 1);
    waiting.current = null;
    come.current = null;
    if (lookIn === null) return;
    void (async () => {
      const opened = await (ready.current ??= commands.openFinder());
      await marked.catch(() => {});
      if (mine !== turn.current) return;
      const result = opened.status === "error" ? opened : await commands.find(text, lookIn);
      if (mine !== turn.current) return;
      if (result.status === "error") {
        setProblem(result.error);
        return;
      }
      const now = { text, lookIn, hits: result.data };
      come.current = now;
      setProblem(null);
      setFound(now);
      waiting.current?.(now);
      waiting.current = null;
    })();
    return () => {
      turn.current += 1;
    };
  }, [text, lookIn]);

  const isOfNow = found !== null && found.text === text && found.lookIn === lookIn;
  const once = useCallback((then: (found: Found) => void) => {
    if (come.current !== null) then(come.current);
    else waiting.current = then;
  }, []);
  // What was found in one place says nothing of the other.
  return { found: found?.lookIn === lookIn ? found : null, isOfNow, problem, once };
}
