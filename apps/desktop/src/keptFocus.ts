// Who uses the keyboard never loses their place. What has the focus may go because of what it did
// (a notice that is closed, the last request of the history, Cancel once the send ends) or may be
// turned off, and the page would leave the focus nowhere: the next Tab would start from the
// window's first button. It goes to the nearest place instead. What knows better where it should
// go says so by moving it itself: this only acts when nothing has it.
import { focusableIn, regionOf } from "./regions";

/** Something around what had the focus, and which of its children led there. */
type Around = { readonly element: Element; readonly at: number };
type Place = { readonly element: HTMLElement; readonly around: readonly Around[] };

/** What holds one thing after another: another takes the place of the one that went. */
const LISTS = "tbody, ul, ol, [role=list], [role=listbox]";

function placeOf(element: HTMLElement): Place {
  const around: Around[] = [];
  const top = element.closest("dialog") ?? regionOf(element);
  for (let child: Element = element; child !== top && child.parentElement !== null; child = child.parentElement) {
    around.push({ element: child.parentElement, at: [...child.parentElement.children].indexOf(child) });
  }
  return { element, around };
}

function canHaveFocus(element: HTMLElement): boolean {
  return element.isConnected && !element.matches(":disabled") && element.closest("[hidden], [inert]") === null;
}

const nameOf = (element: Element) => (element.getAttribute("aria-label") ?? element.textContent).trim();

/** In `within`: the control that is the same as `gone` drawn again, else the one that says it goes
 *  first, else the first. */
function bestIn(within: Element, gone: HTMLElement): HTMLElement | null {
  const all = focusableIn(within);
  const same = all.find((one) => one.localName === gone.localName && one.role === gone.role && nameOf(one) === nameOf(gone));
  return same ?? all.find((one) => one.matches("[data-autofocus]")) ?? all[0] ?? null;
}

function nearest({ element, around }: Place): HTMLElement | null {
  for (const { element: parent, at } of around) {
    if (!parent.isConnected) continue;
    const taking = parent.matches(LISTS) ? parent.children[Math.min(at, parent.children.length - 1)] : undefined;
    const found = (taking === undefined ? null : bestIn(taking, element)) ?? bestIn(parent, element);
    if (found !== null) return found;
  }
  return null;
}

/** Where to go when the whole region went: the side panel is opened from the activity bar, and
 *  the open request leaves its place to another, or to the welcome screen. */
function afterRegion(root: Document, { element, around }: Place): HTMLElement | null {
  const wasSide = around.some((one) => one.element.matches("aside.sidebar"));
  const next = ["dialog[open]", ...(wasSide ? [".activity-bar"] : []), ".tab-panel:not([hidden])", ".welcome", ".activity-bar"];
  for (const selector of next) {
    const region = root.querySelector(selector);
    const found = region === null ? null : bestIn(region, element);
    if (found !== null) return found;
  }
  return null;
}

/** Keeps the focus somewhere in the page from now on, until what it returns is called. */
export function keepFocus(root: Document): () => void {
  let last: Place | null = null;
  // Under a dialog: what it takes the focus back to may have gone with what the dialog did.
  let under: Place | null = null;
  let frame = 0;
  const onFocus = ({ target }: FocusEvent) => {
    if (!(target instanceof HTMLElement)) return;
    last = placeOf(target);
    if (target.closest("dialog") === null) under = last;
  };
  const onLeave = () => {
    // Someone who presses on nothing leaves it on purpose. Asked once what is removing it, if
    // something is, has ended.
    queueMicrotask(() => {
      if (root.activeElement === root.body && last !== null && canHaveFocus(last.element)) last = null;
    });
  };
  const look = () => {
    frame = 0;
    if (last === null || canHaveFocus(last.element)) return;
    const active = root.activeElement;
    if (active !== null && active !== root.body && active !== last.element) return;
    const wasUnder = last === under ? null : under;
    const back = wasUnder !== null && canHaveFocus(wasUnder.element) ? wasUnder.element : null;
    const to = nearest(last) ?? back ?? (wasUnder === null ? null : nearest(wasUnder)) ?? afterRegion(root, wasUnder ?? last);
    to?.focus();
  };
  // Looked at before the next drawing, once everything that moves the focus itself has done it.
  const changes = new MutationObserver(() => {
    if (frame === 0) frame = requestAnimationFrame(look);
  });
  root.addEventListener("focusin", onFocus);
  root.addEventListener("focusout", onLeave);
  changes.observe(root.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["disabled", "hidden", "inert"] });
  return () => {
    root.removeEventListener("focusin", onFocus);
    root.removeEventListener("focusout", onLeave);
    changes.disconnect();
    cancelAnimationFrame(frame);
  };
}
