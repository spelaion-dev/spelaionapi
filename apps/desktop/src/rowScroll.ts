// The scroll of rows that are all as tall, of which only the ones in sight are in the page: by
// the wheel and the scrollbar, and to a place. A list of any length is scrolled (`scroll.ts`).
import { isScaled, maxContentTop, type ScrollMap, scrollMap, toContent, toScroll, wheelPixels } from "./scroll";

/** A row's height, by the size of its letters. */
const LEADING = 1.5;

export class RowScroll {
  /** As tall as every row together: what scrolls. */
  readonly space = document.createElement("div");
  /** What is in sight: it stays while the space scrolls under it. */
  readonly window = document.createElement("div");
  rowH = 1;
  /** The position in the content of what is at the top. With a scaled scroll, the container's
   *  own is not fine enough to say it. */
  top = 0;
  private map: ScrollMap = scrollMap(0, 0);
  /** Where this left the container's scroll: any other place is the person's. */
  private left = 0;
  private readonly resized: ResizeObserver;

  /** `host` is the element that scrolls, and `draw` puts in it the rows that are in sight.
   *  `heads` says how many rows are always at the top, over the ones that scroll. */
  constructor(
    private readonly host: HTMLElement,
    private rows: number,
    private readonly draw: () => void,
    private readonly heads = 0,
  ) {
    this.space.className = "body-space";
    this.window.className = "body-window";
    this.space.append(this.window);
    host.replaceChildren(this.space);
    host.addEventListener("scroll", this.onScroll);
    host.addEventListener("wheel", this.onWheel, { passive: false });
    this.resized = new ResizeObserver(() => this.measure());
    this.resized.observe(host);
  }

  destroy(): void {
    this.resized.disconnect();
    this.host.removeEventListener("scroll", this.onScroll);
    this.host.removeEventListener("wheel", this.onWheel);
    this.host.replaceChildren();
  }

  get viewportH(): number {
    return this.map.viewportH;
  }

  get end(): number {
    return maxContentTop(this.map);
  }

  /** The rows in sight: from the first, up to the last without it. */
  inSight(): { readonly first: number; readonly end: number } {
    const first = Math.floor(this.top / this.rowH);
    return { first, end: Math.min(this.rows, Math.ceil((this.top + this.map.viewportH) / this.rowH)) };
  }

  setRows(rows: number): void {
    this.rows = rows;
    this.top = 0;
    this.measure();
  }

  /** There are more rows at the end. With `toEnd` the last ones are brought into sight. */
  grow(rows: number, toEnd: boolean): void {
    this.rows = rows;
    if (toEnd) this.top = rows * this.rowH;
    this.measure();
  }

  setFontSize(fontSize: number): void {
    const row = this.top / this.rowH;
    this.rowH = Math.round(fontSize * LEADING);
    this.host.style.setProperty("--body-font-size", `${fontSize}px`);
    this.host.style.setProperty("--body-row-h", `${this.rowH}px`);
    this.top = row * this.rowH;
    this.measure();
  }

  /** The container's size or the rows' height changed. */
  private measure(): void {
    // Its tab is behind another: it has no size, and keeps its place.
    if (this.host.clientHeight === 0) return;
    const headH = this.heads * this.rowH;
    this.map = scrollMap(this.rows * this.rowH, Math.max(0, this.host.clientHeight - headH));
    this.space.style.height = `${this.map.spacerH + headH}px`;
    this.window.style.height = `${Math.min(this.map.contentH, this.map.viewportH) + headH}px`;
    this.place(this.top);
  }

  place(top: number): void {
    this.top = Math.min(Math.max(0, top), maxContentTop(this.map));
    this.host.scrollTop = toScroll(this.map, this.top);
    this.left = this.host.scrollTop;
    this.draw();
  }

  /** Scrolls as little as it can for a row to be whole in sight. */
  bring(row: number): void {
    const top = row * this.rowH;
    if (top < this.top) this.place(top);
    else if (top + this.rowH > this.top + this.map.viewportH) this.place(top + this.rowH - this.map.viewportH);
  }

  private readonly onScroll = (): void => {
    if (this.host.clientHeight === 0 || this.host.scrollTop === this.left) return;
    this.left = this.host.scrollTop;
    this.top = toContent(this.map, this.left);
    this.draw();
  };

  /** Scaled, a turn of the wheel would pass over rows: it moves the content itself. */
  private readonly onWheel = (event: WheelEvent): void => {
    if (!isScaled(this.map) || event.ctrlKey || event.shiftKey || event.deltaY === 0) return;
    event.preventDefault();
    this.host.scrollLeft += event.deltaX;
    this.place(this.top + wheelPixels(event.deltaY, event.deltaMode, this.rowH, this.map.viewportH));
  };
}
