// Draws a table: only the cells in sight, straight into the page and never through React's
// state. The names of its columns stay at the top, and the number of each row at the left.
import type { CellItem, ColumnItem, SortItem, TableRowItem } from "./bindings";
import { RowPages } from "./rowPages";
import { RowScroll } from "./rowScroll";

/** The columns that are read together. */
export const BLOCK = 50;

/** How wide a column is, in characters: its longest value, between these, and its margins. */
const NARROWEST = 4;
const WIDEST = 40;
const MARGINS = 2;
/** The arrow of the column that it is sorted by. */
const ARROW = 3;

/** The row of the names. */
const HEAD = -1;

export type TableTexts = {
  /** What a column with no name is called, by its number from 1. */
  readonly unnamed: (column: number) => string;
  readonly rowNumber: string;
};

type Read = (first: number, count: number, firstColumn: number, columns: number) => Promise<readonly TableRowItem[] | null>;
type Cell = { readonly row: number; readonly column: number };
type Drawn = { readonly element: HTMLElement; readonly number: HTMLElement; readonly cells: Map<number, HTMLElement> };

function element(className: string, role: string): HTMLElement {
  const made = document.createElement("div");
  made.className = className;
  made.setAttribute("role", role);
  return made;
}

export class TableViewer {
  private readonly scroll: RowScroll;
  private readonly head = element("table-row table-head", "row");
  private readonly corner = element("table-number", "columnheader");
  private readonly names = new Map<number, HTMLElement>();
  private readonly body = element("table-rows", "rowgroup");
  private readonly drawn = new Map<number, Drawn>();
  /** The rows of each block of columns that is in sight. */
  private readonly blocks = new Map<number, RowPages<TableRowItem>>();
  /** Where each column starts, in characters, and where the last one ends. */
  private readonly starts: number[] = [0];
  private readonly digits: number;
  /** A character's width; `null` until it is measured, which takes that the table is seen. */
  private measured: number | null = null;
  private rows = 0;
  private sort: SortItem | null = null;
  private here: Cell = { row: HEAD, column: 0 };
  private read: Read = async () => null;

  /** `host` is the element that scrolls; `rows` is how many there can be. `onSort` is told the
   *  column whose name is chosen, and `onCopy` the cell that is copied. */
  constructor(
    private readonly host: HTMLElement,
    rows: number,
    private readonly columns: readonly ColumnItem[],
    private readonly texts: TableTexts,
    fontSize: number,
    private readonly onSort: (column: number) => void,
    private readonly onCopy: (row: number, column: number) => void,
  ) {
    this.digits = String(rows).length;
    for (const [column, { name, longest }] of columns.entries()) {
      const named = name === null ? texts.unnamed(column + 1).length : 0;
      const width = Math.min(Math.max(longest, named, NARROWEST), WIDEST) + MARGINS + ARROW;
      this.starts.push((this.starts.at(-1) ?? 0) + width);
    }
    this.corner.ariaLabel = texts.rowNumber;
    this.corner.ariaColIndex = "1";
    this.head.ariaRowIndex = "1";
    this.head.append(this.corner);
    this.scroll = new RowScroll(host, 0, () => this.draw(), 1);
    this.scroll.window.append(this.head, this.body);
    host.style.setProperty("--table-number-w", `${this.digits + MARGINS}ch`);
    host.ariaColCount = String(columns.length + 1);
    host.addEventListener("scroll", this.onScroll);
    host.addEventListener("keydown", this.onKey);
    host.addEventListener("click", this.onClick);
    this.setFontSize(fontSize);
  }

  destroy(): void {
    this.forget();
    this.host.removeEventListener("scroll", this.onScroll);
    this.host.removeEventListener("keydown", this.onKey);
    this.host.removeEventListener("click", this.onClick);
    this.host.removeAttribute("aria-activedescendant");
    this.scroll.destroy();
  }

  setFontSize(fontSize: number): void {
    this.host.style.setProperty("--body-font-size", `${fontSize}px`);
    this.measured = null;
    this.scroll.space.style.minWidth = `${this.digits + MARGINS + (this.starts.at(-1) ?? 0)}ch`;
    this.scroll.setFontSize(fontSize);
  }

  /** Other rows are seen, or in another order. `read` gives a window of them, or `null` once
   *  they cannot be read. */
  show(rows: number, sort: SortItem | null, read: Read): void {
    this.forget();
    this.rows = rows;
    this.sort = sort;
    this.read = read;
    this.host.ariaRowCount = String(rows + 1);
    if (this.here.row >= rows) this.here = { row: HEAD, column: this.here.column };
    for (const name of this.names.values()) name.remove();
    this.names.clear();
    this.scroll.setRows(rows);
  }

  private forget(): void {
    for (const pages of this.blocks.values()) pages.stop();
    this.blocks.clear();
    for (const { element } of this.drawn.values()) element.remove();
    this.drawn.clear();
  }

  private get letterW(): number {
    if (this.measured !== null) return this.measured;
    const ruler = document.createElement("span");
    ruler.textContent = "0".repeat(100);
    this.corner.replaceChildren(ruler);
    const { width } = ruler.getBoundingClientRect();
    this.corner.replaceChildren();
    // Its tab is behind another.
    if (width === 0) return 1;
    this.measured = width / 100;
    return this.measured;
  }

  /** The width of what is always at the left, and of what is left for the columns. */
  private widths(): { readonly numberW: number; readonly seenW: number } {
    const numberW = (this.digits + MARGINS) * this.letterW;
    return { numberW, seenW: Math.max(0, this.host.clientWidth - numberW) };
  }

  /** The columns in sight: from the first, up to the last without it. */
  private columnsInSight(): { readonly first: number; readonly end: number } {
    const from = this.host.scrollLeft / this.letterW;
    const to = from + this.widths().seenW / this.letterW;
    let first = 0;
    while (first < this.columns.length - 1 && (this.starts[first + 1] ?? 0) <= from) first += 1;
    let end = first;
    while (end < this.columns.length && (this.starts[end] ?? 0) < to) end += 1;
    return { first, end };
  }

  private pagesOf(block: number): RowPages<TableRowItem> {
    const known = this.blocks.get(block);
    if (known) return known;
    const { read } = this;
    const pages = new RowPages<TableRowItem>((first, count) => read(first, count, block * BLOCK, BLOCK), () => this.draw());
    this.blocks.set(block, pages);
    return pages;
  }

  private item(row: number, column: number): CellItem | null | undefined {
    return this.blocks.get(Math.floor(column / BLOCK))?.row(row)?.cells[column % BLOCK];
  }

  private draw(): void {
    const { first, end } = this.scroll.inSight();
    const columns = this.columnsInSight();
    if (this.host.clientHeight === 0) return;
    const wanted = new Set<number>([Math.floor(columns.first / BLOCK)]);
    for (let column = columns.first; column < columns.end; column += 1) wanted.add(Math.floor(column / BLOCK));
    for (const [block, pages] of this.blocks) {
      if (wanted.has(block)) continue;
      pages.stop();
      this.blocks.delete(block);
    }
    if (end > first) for (const block of wanted) this.pagesOf(block).want(first, end);

    this.drawNames(columns.first, columns.end);
    for (const [row, { element }] of this.drawn) {
      if (row >= first && row < end) continue;
      element.remove();
      this.drawn.delete(row);
    }
    let before: Element | null = null;
    for (let row = first; row < end; row += 1) {
      let drawn = this.drawn.get(row);
      if (drawn === undefined) {
        drawn = { element: element("table-row", "row"), number: element("table-number", "rowheader"), cells: new Map() };
        drawn.element.ariaRowIndex = String(row + 2);
        drawn.number.ariaColIndex = "1";
        drawn.element.append(drawn.number);
        this.drawn.set(row, drawn);
        if (before === null) this.body.prepend(drawn.element);
        else before.after(drawn.element);
      }
      before = drawn.element;
      this.fill(drawn, row, columns.first, columns.end);
    }
    this.body.style.transform = `translateY(${first * this.scroll.rowH - this.scroll.top}px)`;
    this.mark();
  }

  private put(cell: HTMLElement, column: number): void {
    cell.ariaColIndex = String(column + 2);
    cell.style.left = `calc(var(--table-number-w) + ${this.starts[column] ?? 0}ch)`;
    cell.style.width = `${(this.starts[column + 1] ?? 0) - (this.starts[column] ?? 0)}ch`;
  }

  private drawNames(first: number, end: number): void {
    for (const [column, name] of this.names) {
      if (column >= first && column < end) continue;
      name.remove();
      this.names.delete(column);
    }
    for (let column = first; column < end; column += 1) {
      if (this.names.has(column)) continue;
      const name = element("table-cell table-name", "columnheader");
      this.put(name, column);
      const text = document.createElement("span");
      text.className = "table-text";
      text.textContent = this.columns[column]?.name ?? this.texts.unnamed(column + 1);
      name.title = text.textContent;
      name.append(text);
      if (this.sort?.column === column) {
        name.ariaSort = this.sort.descending ? "descending" : "ascending";
        const arrow = document.createElement("span");
        arrow.ariaHidden = "true";
        arrow.textContent = this.sort.descending ? "↓" : "↑";
        name.append(arrow);
      } else name.ariaSort = "none";
      this.names.set(column, name);
      this.head.append(name);
    }
  }

  private fill(drawn: Drawn, row: number, first: number, end: number): void {
    for (const [column, cell] of drawn.cells) {
      if (column >= first && column < end) continue;
      cell.remove();
      drawn.cells.delete(column);
    }
    if (drawn.number.textContent === "") {
      const place = this.blocks.get(Math.floor(first / BLOCK))?.row(row)?.place;
      if (place !== undefined) drawn.number.textContent = String(place + 1);
    }
    for (let column = first; column < end; column += 1) {
      if (drawn.cells.has(column)) continue;
      const item = this.item(row, column);
      // It has not been read yet.
      if (item === undefined) continue;
      const cell = element("table-cell", "gridcell");
      this.put(cell, column);
      if (item !== null) {
        cell.dataset.kind = item.kind;
        const text = item.isCut ? `${item.text}…` : item.text;
        cell.textContent = text;
        if (text.length > WIDEST) cell.title = text;
      }
      drawn.cells.set(column, cell);
      drawn.element.append(cell);
    }
  }

  private cellAt({ row, column }: Cell): HTMLElement | undefined {
    return row === HEAD ? this.names.get(column) : this.drawn.get(row)?.cells.get(column);
  }

  /** Marks the cell where the person is, if it is in sight. */
  private mark(): void {
    const cell = this.cellAt(this.here);
    for (const old of this.host.querySelectorAll(".table-here")) {
      if (old === cell) continue;
      old.classList.remove("table-here");
      old.removeAttribute("id");
    }
    if (cell === undefined) {
      this.host.removeAttribute("aria-activedescendant");
      return;
    }
    cell.classList.add("table-here");
    cell.id = `${this.host.id}-here`;
    this.host.setAttribute("aria-activedescendant", cell.id);
  }

  private go(to: Cell): void {
    const row = Math.min(Math.max(HEAD, to.row), this.rows - 1);
    const column = Math.min(Math.max(0, to.column), this.columns.length - 1);
    this.here = { row, column };
    const { seenW } = this.widths();
    const start = (this.starts[column] ?? 0) * this.letterW;
    const end = (this.starts[column + 1] ?? 0) * this.letterW;
    if (start < this.host.scrollLeft || end - start > seenW) this.host.scrollLeft = start;
    else if (end > this.host.scrollLeft + seenW) this.host.scrollLeft = Math.ceil(end - seenW);
    if (row !== HEAD) this.scroll.bring(row);
    this.draw();
  }

  /** Sideways: the rows are the scroll's. */
  private readonly onScroll = (): void => this.draw();

  private readonly onClick = (event: MouseEvent): void => {
    const target = event.target instanceof Element ? event.target.closest(".table-cell") : null;
    if (target === null || this.columns.length === 0) return;
    for (const [column, name] of this.names) {
      if (name !== target) continue;
      this.go({ row: HEAD, column });
      this.onSort(column);
      return;
    }
    for (const [row, { cells }] of this.drawn) {
      for (const [column, cell] of cells) if (cell === target) this.go({ row, column });
    }
  };

  private readonly onKey = (event: KeyboardEvent): void => {
    if (this.columns.length === 0 || event.altKey || event.shiftKey) return;
    const { row, column } = this.here;
    const isCommand = event.ctrlKey || event.metaKey;
    if (isCommand && event.key.toLowerCase() === "c") {
      // A text that is selected is what is copied.
      if (row === HEAD || !(getSelection()?.isCollapsed ?? true)) return;
      event.preventDefault();
      this.onCopy(row, column);
      return;
    }
    if (!isCommand && row === HEAD && (event.key === "Enter" || event.key === " ")) {
      event.preventDefault();
      this.onSort(column);
      return;
    }
    const to = this.target(event.key, isCommand);
    if (to === null) return;
    event.preventDefault();
    this.go(to);
  };

  private target(key: string, isCommand: boolean): Cell | null {
    const { row, column } = this.here;
    if (isCommand && key !== "Home" && key !== "End") return null;
    const page = Math.max(1, Math.floor(this.scroll.viewportH / this.scroll.rowH) - 1);
    switch (key) {
      case "ArrowDown":
        return { row: row + 1, column };
      case "ArrowUp":
        return { row: row - 1, column };
      case "ArrowRight":
        return { row, column: column + 1 };
      case "ArrowLeft":
        return { row, column: column - 1 };
      case "PageDown":
        return { row: row + page, column };
      case "PageUp":
        return { row: Math.max(Math.min(row, 0), row - page), column };
      case "Home":
        return isCommand ? { row: 0, column: 0 } : { row, column: 0 };
      case "End":
        return isCommand ? { row: this.rows - 1, column: this.columns.length - 1 } : { row, column: this.columns.length - 1 };
      default:
        return null;
    }
  }
}
