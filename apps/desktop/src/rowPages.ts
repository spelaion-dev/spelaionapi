// The rows of an answer's body near the ones in sight. They are read from the core a page at a
// time, one read at once: while the person drags the scrollbar over a long body, what they have
// already passed is not read.

/** The rows of a page. */
export const PAGE = 200;
/** The pages that are kept. */
const KEPT = 12;

export class RowPages<Row> {
  private readonly read: (first: number, count: number) => Promise<readonly Row[] | null>;
  private readonly arrived: () => void;
  /** The one used last, last. */
  private readonly pages = new Map<number, readonly Row[]>();
  /** The ones whose rows may be others by now: they are shown until they have been read again. */
  private readonly old = new Set<number>();
  private wanted: readonly number[] = [];
  /** The page that is being read. */
  private reading: number | null = null;
  private stopped = false;

  /** `read` gives the rows from `first`, or `null` when they cannot be read: then no more are.
   *  `arrived` is told when some come. */
  constructor(read: (first: number, count: number) => Promise<readonly Row[] | null>, arrived: () => void) {
    this.read = read;
    this.arrived = arrived;
  }

  /** The row, if it has been read. */
  row(at: number): Row | undefined {
    return this.pages.get(Math.floor(at / PAGE))?.[at % PAGE];
  }

  /** The rows from `first` up to `end`, without it, are in sight: reads the ones that are not
   *  here. */
  want(first: number, end: number): void {
    const wanted: number[] = [];
    for (let page = Math.floor(first / PAGE); page * PAGE < end; page += 1) wanted.push(page);
    this.wanted = wanted;
    for (const page of wanted) {
      const rows = this.pages.get(page);
      if (rows === undefined) continue;
      this.pages.delete(page);
      this.pages.set(page, rows);
    }
    void this.next();
  }

  /** There are more rows, and the ones from `first` may be others: they are read again when they
   *  are in sight. */
  changed(first: number): void {
    for (const page of this.pages.keys()) if ((page + 1) * PAGE > first) this.old.add(page);
    if (this.reading !== null && (this.reading + 1) * PAGE > first) this.old.add(this.reading);
  }

  stop(): void {
    this.stopped = true;
  }

  private async next(): Promise<void> {
    while (this.reading === null && !this.stopped) {
      const page = this.wanted.find((one) => !this.pages.has(one) || this.old.has(one));
      if (page === undefined) return;
      this.reading = page;
      this.old.delete(page);
      const rows = await this.read(page * PAGE, PAGE);
      this.reading = null;
      if (this.stopped) return;
      if (rows === null) {
        this.stopped = true;
        return;
      }
      this.pages.set(page, rows);
      for (const old of this.pages.keys()) {
        if (this.pages.size <= KEPT) break;
        this.pages.delete(old);
        this.old.delete(old);
      }
      this.arrived();
    }
  }
}
