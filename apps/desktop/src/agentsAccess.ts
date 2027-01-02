// What Settings shows of what agents may use: the search over it. The core says what there is, and
// reads and writes the file.
import type { CollectionForAgentsItem, ForAgentsItem_Serialize as ForAgentsItem, PlaceForAgentsItem_Serialize as PlaceForAgentsItem } from "./bindings";

/** Whether every word of `query` is in the name of the collection or in that of its team. */
function matches({ name }: CollectionForAgentsItem, team: string | null, query: string): boolean {
  const all = [team, name].join(" ").toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) => all.includes(word));
}

/** The folders with a collection that `query` finds, each with those alone. */
export function placesWith({ places }: ForAgentsItem, query: string): readonly PlaceForAgentsItem[] {
  const found = places.map((place) => ({ ...place, collections: place.collections.filter((one) => matches(one, place.team, query)) }));
  return found.filter(({ collections }) => collections.length > 0);
}
