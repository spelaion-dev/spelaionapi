// What the review of a team's folder says, as the page shows it. What is trusted is the core's to
// say: the page only has the number of what it shows.
import type { ChangeItem_Serialize as ChangeItem } from "./bindings";

/** Whether something is new, is not there any more, or says something else. */
export function changeKind(changes: readonly ChangeItem[]): "new" | "gone" | "changed" {
  if (changes.every(({ before }) => before === null)) return "new";
  return changes.every(({ after }) => after === null) ? "gone" : "changed";
}
