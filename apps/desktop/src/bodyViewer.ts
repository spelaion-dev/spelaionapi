// Draws an answer's body: only the rows in sight, straight into the page and never through
// React's state. It scrolls bodies of any length (`scroll.ts`), by the wheel, the scrollbar and
// the keyboard.
import type { BodyRowItem_Serialize as BodyRowItem, FoundItem, SizeItem } from "./bindings";
import { RowPages } from "./rowPages";
import { RowScroll } from "./rowScroll";

/** How many characters of `text` are before the point (x, y) of the window. */
function columnAt(text: Element, x: number, y: number): number {
  const position = "caretPositionFromPoint" in document ? document.caretPositionFromPoint(x, y) : null;
  // The WebKit of macOS and Linux only had this one until lately.
  const range = position === null && "caretRangeFromPoint" in document ? document.caretRangeFromPoint(x, y) : null;
  const node = position?.offsetNode ?? range?.startContainer;
  const offset = position?.offset ?? range?.startOffset;
  if (node === undefined || offset === undefined || !text.contains(node)) return 0;
  const before = document.createRange();
  before.setStart(text, 0);
  before.setEnd(node, offset);
  return before.toString().length;
}

/** A row's element, and what is in it. */
type Drawn = { readonly element: HTMLElement; item: BodyRowItem | null };

const isSame = (one: BodyRowItem | null, other: BodyRowItem) => one === other || (one?.text === other.text && one.line === other.line && one.heading === other.heading);

function span(className: string, ...content: (string | Node)[]): HTMLElement {
  const element = document.createElement("span");
  element.className = className;
  element.append(...content);
  return element;
}

export class BodyViewer {
  private readonly shift = document.createElement("div");
  private readonly drawn = new Map<number, Drawn>();
  private readonly pages: RowPages<BodyRowItem>;
  private readonly scroll: RowScroll;
  private digits: number;
  /** The widest row seen: the content keeps its width while its rows change. */
  private widest = 0;
  private found: FoundItem | null = null;
  /** The match has not been brought into sight sideways yet: its row is still being read. */
  private seeking = false;
  /** The row that the person is at, if they chose one. */
  private here: number | null = null;

  /** `host` is the element that scrolls; `read` gives rows, or `null` once they cannot be. With
   *  `atEnd` it starts at the last row, and not at the first. `onPlace` is told each place that
   *  the person chooses, by its row and the characters before it. With `hexadecimal`, that is how
   *  the number of a row is said, with so many digits. */
  constructor(
    private readonly host: HTMLElement,
    private size: SizeItem,
    fontSize: number,
    atEnd: boolean,
    read: (first: number, count: number) => Promise<readonly BodyRowItem[] | null>,
    private readonly onPlace: ((row: number, column: number) => void) | null,
    private readonly hexadecimal: number | null = null,
  ) {
    this.digits = this.digitsOf(size.rows);
    this.pages = new RowPages(read, () => this.draw());
    this.scroll = new RowScroll(host, size.rows, () => this.draw());
    this.scroll.window.append(this.shift);
    host.addEventListener("keydown", this.onKey);
    host.addEventListener("click", this.onClick);
    this.setFontSize(fontSize);
    if (atEnd) this.scroll.place(this.scroll.end);
  }

  destroy(): void {
    this.pages.stop();
    this.host.removeEventListener("keydown", this.onKey);
    this.host.removeEventListener("click", this.onClick);
    this.scroll.destroy();
  }

  setFontSize(fontSize: number): void {
    this.widest = 0;
    this.scroll.space.style.minWidth = "";
    this.scroll.setFontSize(fontSize);
  }

  private digitsOf(rows: number): number {
    return this.hexadecimal ?? String(rows).length;
  }

  /** More has come of the body, which is so long now. Who is at its end stays there, and sees it
   *  come, unless a match is what they look at. Anyone else stays where they are. */
  grow(size: SizeItem): void {
    if (size.rows === this.size.rows && size.length === this.size.length) return;
    // The last row may have been the start of one.
    this.pages.changed(this.size.rows - 1);
    const isAtEnd = this.found === null && this.scroll.top >= this.scroll.end - this.scroll.rowH / 2;
    this.size = size;
    const digits = this.digitsOf(size.rows);
    if (digits !== this.digits) {
      this.digits = digits;
      for (const drawn of this.drawn.values()) drawn.item = null;
    }
    this.scroll.grow(size.rows, isAtEnd);
  }

  /** Marks a match and brings it into sight; `null` marks none. */
  show(found: FoundItem | null): void {
    const before = this.found;
    this.found = found;
    for (const row of [before?.row, found?.row]) {
      const drawn = row === undefined ? undefined : this.drawn.get(row);
      if (drawn) drawn.item = null;
    }
    this.seeking = found !== null;
    if (found !== null) this.choose(found.row, found.column);
    if (found !== null) {
      const { top, rowH, viewportH } = this.scroll;
      const at = found.row * rowH;
      if (at < top || at + rowH > top + viewportH) {
        this.scroll.place(at - (viewportH - rowH) / 2);
        return;
      }
    }
    this.draw();
  }

  private readonly onClick = (event: MouseEvent): void => {
    const target = event.target instanceof Element ? event.target.closest(".body-row") : null;
    const drawn = [...this.drawn].find(([, { element }]) => element === target);
    const text = target?.querySelector(".body-text");
    if (!drawn || !text) return;
    const isPast = event.clientX > text.getBoundingClientRect().right;
    this.choose(drawn[0], isPast ? (text.textContent?.length ?? 0) : columnAt(text, event.clientX, event.clientY));
  };

  /** The person is at a place: its row is marked. */
  private choose(row: number, column: number): void {
    if (this.onPlace === null) return;
    this.drawn.get(this.here ?? -1)?.element.classList.remove("body-row-here");
    this.here = row;
    this.drawn.get(row)?.element.classList.add("body-row-here");
    this.onPlace(row, column);
  }

  /** Goes to the row that is `step` from the one where the person is, by the keyboard. */
  private walk(step: number): void {
    const first = Math.ceil(this.scroll.top / this.scroll.rowH);
    const row = this.here === null ? first : Math.min(Math.max(0, this.here + step), this.size.rows - 1);
    this.scroll.bring(row);
    // What it says starts after its spaces.
    this.choose(row, Math.max(0, this.pages.row(row)?.text.search(/\S/) ?? 0));
  }

  private readonly onKey = (event: KeyboardEvent): void => {
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (event.altKey && step !== 0 && this.onPlace !== null && !event.ctrlKey && !event.metaKey && !event.shiftKey) {
      event.preventDefault();
      this.walk(step);
      return;
    }
    if (event.altKey || event.metaKey) return;
    const to = this.target(event.key, event.shiftKey);
    if (to === null || (event.ctrlKey && event.key !== "Home" && event.key !== "End")) return;
    event.preventDefault();
    this.scroll.place(to);
  };

  private target(key: string, shift: boolean): number | null {
    const { top, rowH, viewportH, end } = this.scroll;
    const page = viewportH - rowH;
    switch (key) {
      case "ArrowDown":
        return top + rowH;
      case "ArrowUp":
        return top - rowH;
      case "PageDown":
        return top + page;
      case "PageUp":
        return top - page;
      case " ":
        return top + (shift ? -page : page);
      case "Home":
        return 0;
      case "End":
        return end;
      default:
        return null;
    }
  }

  private draw(): void {
    const { first, end } = this.scroll.inSight();
    this.pages.want(first, end);
    for (const [row, { element }] of this.drawn) {
      if (row >= first && row < end) continue;
      element.remove();
      this.drawn.delete(row);
    }
    // A row that stays keeps its element, and with it what the person selected in it.
    let before: Element | null = null;
    for (let row = first; row < end; row += 1) {
      let drawn = this.drawn.get(row);
      if (drawn === undefined) {
        const element = document.createElement("div");
        element.className = row === this.here ? "body-row body-row-here" : "body-row";
        drawn = { element, item: null };
        this.drawn.set(row, drawn);
        if (before === null) this.shift.prepend(element);
        else before.after(element);
      }
      before = drawn.element;
      const item = this.pages.row(row);
      if (item !== undefined && !isSame(drawn.item, item)) {
        this.fill(drawn.element, row, item);
        drawn.item = item;
      }
    }
    this.shift.style.transform = `translateY(${first * this.scroll.rowH - this.scroll.top}px)`;
    const width = this.scroll.window.scrollWidth;
    if (width > this.widest) {
      this.widest = width;
      this.scroll.space.style.minWidth = `max(100%, ${width}px)`;
    }
    if (this.seeking) this.seek();
  }

  private fill(element: HTMLElement, row: number, { line, heading, text }: BodyRowItem): void {
    const number = span("body-line", (line === null ? "" : line.toString(this.hexadecimal === null ? 10 : 16)).padStart(this.digits, this.hexadecimal === null ? " " : "0"));
    number.ariaHidden = "true";
    const content = span("body-text");
    const found = this.found?.row === row ? this.found : null;
    // A match can start in what is said of an event and end in its data: each has its part.
    const part = (from: number, to: number): (string | Node)[] => {
      const start = Math.min(Math.max(from, found?.column ?? to), to);
      const end = Math.min(Math.max(start, (found?.column ?? to) + (found?.length ?? 0)), to);
      if (start === end) return [text.slice(from, to)];
      const mark = document.createElement("mark");
      mark.className = "body-mark";
      mark.append(text.slice(start, end));
      return [text.slice(from, start), mark, text.slice(end, to)];
    };
    if (heading > 0) content.append(span("body-heading", ...part(0, heading)));
    content.append(...part(heading, text.length));
    element.replaceChildren(number, content);
  }

  /** Scrolls sideways to the match, when it is out of sight. */
  private seek(): void {
    const drawn = this.found === null ? undefined : this.drawn.get(this.found.row);
    const mark = drawn?.item ? drawn.element.querySelector(".body-mark") : null;
    const numbers = drawn?.element.querySelector(".body-line");
    if (!mark || !numbers) return;
    this.seeking = false;
    const seen = this.host.getBoundingClientRect();
    const place = mark.getBoundingClientRect();
    const from = seen.left + numbers.getBoundingClientRect().width;
    const to = seen.left + this.host.clientWidth;
    if (place.left >= from && place.right <= to) return;
    this.host.scrollLeft += place.left - from - (to - from) / 3;
  }
}
