// The scroll of a long list past the browser's height cap: SpelaionDB's
// (`033bed59`, `apps/desktop/src/grid/scroll.ts`).
//
// The list scrolls a container whose spacer is as tall as all its rows. Chromium (WebView2) and
// WebKit cap an element's height at 33,554,428 px (their layout unit's limit), so a taller
// spacer stops growing and the rows after it cannot be reached. Past `MAX_SPACER_H` the spacer
// stays at that height and a scroll position is scaled to a position in the content: the top of
// the scroll is the first row, its end is the last one. Below it nothing is scaled and a scroll
// position is a content position.

/** The tallest spacer, safely under both engines' cap. */
export const MAX_SPACER_H = 30_000_000;

/** How a scroll position maps to the content for one content height and viewport. */
export interface ScrollMap {
  /** The height of every row. */
  contentH: number;
  /** The spacer's height: the content's, or `maxSpacerH` past it. */
  spacerH: number;
  /** The scroll container's visible height. */
  viewportH: number;
}

/**
 * The tallest spacer at a device pixel ratio. The engines' cap counts zoomed pixels: at an
 * interface size of 150 % (the webview's zoom), or on a monitor scaled to 150 %, a
 * spacer of `MAX_SPACER_H` CSS pixels would pass it and be cut short, and the last rows could
 * not be reached. So the spacer is shorter by the ratio (never taller than `MAX_SPACER_H`).
 */
export function maxSpacerH(pixelRatio: number): number {
  return Math.floor(MAX_SPACER_H / Math.max(1, pixelRatio));
}

/** The page's device pixel ratio; 1 where there is none (the tests). */
function pagePixelRatio(): number {
  const ratio = (globalThis as { devicePixelRatio?: number }).devicePixelRatio;
  return typeof ratio === "number" && ratio > 0 ? ratio : 1;
}

export function scrollMap(contentH: number, viewportH: number, maxH: number = maxSpacerH(pagePixelRatio())): ScrollMap {
  return { contentH, spacerH: Math.min(contentH, maxH), viewportH };
}

/** Whether scroll positions are scaled: the content is taller than the spacer can be. */
export function isScaled(map: ScrollMap): boolean {
  return map.contentH > map.spacerH && map.spacerH > map.viewportH;
}

/** The furthest the content can be scrolled: its height less the viewport's. */
export function maxContentTop(map: ScrollMap): number {
  return Math.max(0, map.contentH - map.viewportH);
}

/** The furthest the container can be scrolled. */
export function maxScrollTop(map: ScrollMap): number {
  return Math.max(0, map.spacerH - map.viewportH);
}

/** The content position shown at a container scroll position. */
export function toContent(map: ScrollMap, scrollTop: number): number {
  const top = Math.min(Math.max(0, scrollTop), maxScrollTop(map));
  if (!isScaled(map)) return top;
  // The end is the end, whatever the division's last digit says.
  if (top === maxScrollTop(map)) return maxContentTop(map);
  return (top * maxContentTop(map)) / maxScrollTop(map);
}

/** The container scroll position that shows a content position. */
export function toScroll(map: ScrollMap, contentTop: number): number {
  const top = Math.min(Math.max(0, contentTop), maxContentTop(map));
  if (!isScaled(map)) return top;
  if (top === maxContentTop(map)) return maxScrollTop(map);
  return (top * maxScrollTop(map)) / maxContentTop(map);
}

/** A wheel event's movement in pixels, from its delta and its unit (pixels, lines or pages). */
export function wheelPixels(delta: number, deltaMode: number, lineH: number, pageH: number): number {
  switch (deltaMode) {
    case 1:
      return delta * lineH;
    case 2:
      return delta * pageH;
    default:
      return delta;
  }
}
