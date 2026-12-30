// What the person changes of the example that the core proposes: which headers go, what is shown
// again and what is hidden too. The core looks at each choice again, and a secret is never shown.
import type { ProposedHeaderItem } from "./bindings";

export type Choice = {
  /** By their place in the answer. `null`: the ones that go by default. */
  readonly headers: readonly number[] | null;
  /** The hidden places that are shown again, by theirs. */
  readonly shown: readonly number[];
  readonly also: readonly string[];
};

export const NO_CHOICE: Choice = { headers: null, shown: [], also: [] };

/** With the header `at` of `headers`, as they are now, or without it. */
export function headersWith(choice: Choice, headers: readonly ProposedHeaderItem[], at: number, goes: boolean): Choice {
  const now = choice.headers ?? headers.flatMap((header, place) => (header.goes ? [place] : []));
  const others = now.filter((place) => place !== at);
  return { ...choice, headers: goes ? [...others, at] : others };
}

/** With the hidden place `at` shown, or hidden again. */
export function shownWith(choice: Choice, at: number, isShown: boolean): Choice {
  const others = choice.shown.filter((place) => place !== at);
  return { ...choice, shown: isShown ? [...others, at] : others };
}
