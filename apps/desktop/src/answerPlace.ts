// Where an answer goes in its tab, below the request or beside it, and how much of the tab it has.
import type { ResponsePlaceItem as AnswerPlace } from "./bindings";

export type { AnswerPlace };

/** What an answer can have of its tab, in percent: the core checks the same. */
export const SIZES = { min: 20, max: 80 } as const;
/** What it has until the person changes it. */
export const USUAL_SIZE = 50;
/** What an arrow key changes. */
const STEP = 5;
/** In pixels of the page: with less, one beside the other would have no room. */
const WIDE = 720;

/** Where it goes in a tab that is `width` wide: in a narrow one always below. */
export function placeIn(width: number, chosen: AnswerPlace): AnswerPlace {
  return width >= WIDE ? chosen : "below";
}

const within = (percent: number) => Math.min(SIZES.max, Math.max(SIZES.min, Math.round(percent)));

/** What the answer has once the line before it moved `moved` pixels, in a tab with `room` of them,
 *  from having `from`. The answer goes last: it has less as the line goes forward. */
export function dragged(from: number, moved: number, room: number): number {
  return room <= 0 ? from : within(from - (moved / room) * 100);
}

/** The same with an arrow key: `1` moves the line forward. */
export function stepped(from: number, step: -1 | 1): number {
  return within(from - step * STEP);
}
