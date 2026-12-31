// Doing the same with several things of the tree, one after another.

/** Runs one work at a time: says no, and does nothing, while another goes on. One that fails in a
 *  way that nobody expects leaves the way free too. */
export function oneAtATime(): (work: () => Promise<void>) => Promise<boolean> {
  let busy = false;
  return async (work) => {
    if (busy) return false;
    busy = true;
    try {
      await work();
    } finally {
      busy = false;
    }
    return true;
  };
}

/** What became of each: those that were done, and why the next one was not. */
export type Followed<D, E> = {
  readonly done: readonly D[];
  readonly failed: { readonly kind: "said"; readonly error: E } | { readonly kind: "unexpected"; readonly detail: string } | null;
};

/** Does `act` with each of `items`, one after another, until one cannot be. `onDone` is told how many
 *  are done. */
export async function untilOneFails<T, D, E>(
  items: readonly T[],
  act: (item: T) => Promise<{ readonly status: "ok"; readonly data: D } | { readonly status: "error"; readonly error: E }>,
  onDone: (count: number) => void,
): Promise<Followed<D, E>> {
  const done: D[] = [];
  for (const item of items) {
    try {
      const result = await act(item);
      if (result.status === "error") return { done, failed: { kind: "said", error: result.error } };
      done.push(result.data);
    } catch (error) {
      return { done, failed: { kind: "unexpected", detail: error instanceof Error ? error.message : String(error) } };
    }
    onDone(done.length);
  }
  return { done, failed: null };
}
