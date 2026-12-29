// The window's regions, and the keys that move the focus between them: the title bar, the
// activity bar, the side panel, the tab strip and the open request (or the welcome screen). An
// editor keeps Tab to indent, so these keys are the way out of it and back. After SpelaionSSH's
// (`a854f14`).

/** The region `step` away from the one at `at` among `count`, around the ends; from none (`at`
 *  of -1), forward is the first and back the last. `null` when there is none to go to. */
export function stepRegion(at: number, count: number, step: 1 | -1): number | null {
  if (count <= 0) return null;
  if (at < 0 || at >= count) return step === 1 ? 0 : count - 1;
  return (at + step + count) % count;
}

/** What a region is, in the page: the elements that are one, in the window's order. */
const REGIONS = [".title-bar", ".activity-bar", "aside.sidebar", ".tab-strip[role=tablist]", ".welcome", ".tab-panel:not([hidden])"];
const FOCUSABLE =
  'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])';

function shown(element: Element): boolean {
  return element instanceof HTMLElement && element.getClientRects().length > 0 && !element.closest("[hidden], [inert]");
}

/** The regions the window shows now, in order. */
export function regionsNow(root: Document): Element[] {
  return REGIONS.flatMap((selector) => [...root.querySelectorAll(selector)]).filter(shown);
}

/** The region an element is in. */
export function regionOf(element: Element): Element | null {
  return element.closest(REGIONS.join(", "));
}

/** What Tab stops at in `within`, in order. */
export function focusableIn(within: Element): HTMLElement[] {
  return [...within.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((element) => shown(element) && element.tabIndex >= 0);
}

/** Where the focus goes in a region it was not in: an editor's text, else the control that
 *  holds the region's tab stop. */
export function entryOf(region: Element): HTMLElement | null {
  const editor = region.querySelector<HTMLElement>(".cm-content");
  if (editor !== null && shown(editor)) return editor;
  return focusableIn(region)[0] ?? null;
}

/** Moves the focus to the region `step` away from the one it is in, back where it was last in
 *  that region when that is still there (`last`, kept by `rememberFocus`). Returns whether it
 *  moved. */
export function moveRegion(root: Document, step: 1 | -1, last: WeakMap<Element, HTMLElement>): boolean {
  const regions = regionsNow(root);
  const active = root.activeElement;
  const at = active === null ? -1 : regions.findIndex((region) => region.contains(active));
  for (let tried = 0, from = at; tried < regions.length; tried++) {
    const to = stepRegion(from, regions.length, step);
    const region = to === null ? undefined : regions[to];
    if (to === null || region === undefined) return false;
    const before = last.get(region);
    const target = before !== undefined && before.isConnected && region.contains(before) && shown(before) ? before : entryOf(region);
    if (target !== null) {
      target.focus();
      if (root.activeElement === target) return true;
    }
    // A region with nothing to focus is passed over.
    from = to;
  }
  return false;
}

/** Keeps, for each region, what last had the focus in it: listened to on `focusin`. */
export function rememberFocus(root: Document, target: EventTarget | null, last: WeakMap<Element, HTMLElement>): void {
  if (!(target instanceof HTMLElement)) return;
  for (const region of regionsNow(root)) if (region.contains(target)) last.set(region, target);
}
