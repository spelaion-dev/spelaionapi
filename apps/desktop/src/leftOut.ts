// What does not arrive as it was in an import or an export, as the page shows it: by kind, each
// with where it was.
import type { TFunction } from "i18next";

type Say = TFunction<"shell">;

type LeftOut<W> = {
  /** The names of what it is in, from the collection in. */
  readonly place: readonly string[];
  readonly what: W;
};

export type Group<K> = { readonly kind: K; readonly items: readonly string[] };

/** By its kind, in the order in which each kind comes first; `detail` is what there is to say of
 *  one besides that. */
export function grouped<W extends { readonly kind: string }>(t: Say, leftOut: readonly LeftOut<W>[], detail: (what: W) => string | null): readonly Group<W["kind"]>[] {
  const groups = new Map<W["kind"], string[]>();
  for (const { place, what } of leftOut) {
    const where = place.join(" / ");
    const more = detail(what);
    const text = more === null ? where : where === "" ? more : t("postman.detailed", { place: where, detail: more });
    const items = groups.get(what.kind);
    if (items === undefined) groups.set(what.kind, [text]);
    else items.push(text);
  }
  return [...groups].map(([kind, items]) => ({ kind, items }));
}
