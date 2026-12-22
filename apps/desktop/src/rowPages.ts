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
  private wanted: readonly number[] = [];
  private reading = false;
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

  stop(): void {
    this.stopped = true;
  }

  private async next(): Promise<void> {
    while (!this.reading && !this.stopped) {
      const page = this.wanted.find((one) => !this.pages.has(one));
      if (page === undefined) return;
      this.reading = true;
      const rows = await this.read(page * PAGE, PAGE);
      this.reading = false;
      if (this.stopped) return;
      if (rows === null) {
        this.stopped = true;
        return;
      }
      this.pages.set(page, rows);
      for (const old of this.pages.keys()) {
        if (this.pages.size <= KEPT) break;
        this.pages.delete(old);
      }
      this.arrived();
    }
  }
}
