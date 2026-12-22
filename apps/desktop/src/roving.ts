// One tab stop for a row of controls, the arrows moving within it (a roving tabindex): the
// activity bar and Settings' categories, as the tab strip and the segmented control
// already are. Tab enters the row on one control and leaves it at the next.

/** Which way the arrows move a row's controls. */
export type Orientation = "vertical" | "horizontal";

/** Where a key moves the focus in a row of `count` controls from the one at `at`: the index
 *  to focus, or null when the key does not move it. The arrows wrap around; Home and End go to
 *  the first and the last. */
export function rovingTarget(key: string, at: number, count: number, orientation: Orientation): number | null {
  if (count <= 0) return null;
  const from = at < 0 || at >= count ? 0 : at;
  const next = orientation === "vertical" ? "ArrowDown" : "ArrowRight";
  const previous = orientation === "vertical" ? "ArrowUp" : "ArrowLeft";
  switch (key) {
    case next:
      return (from + 1) % count;
    case previous:
      return (from - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

/** The control that holds the row's one tab stop: the one last focused while it is still in
 *  the row, else the chosen one, else the first. */
export function rovingStop<T>(items: readonly T[], focused: T | null, chosen: T | null): T | null {
  if (focused !== null && items.includes(focused)) return focused;
  if (chosen !== null && items.includes(chosen)) return chosen;
  return items[0] ?? null;
}
