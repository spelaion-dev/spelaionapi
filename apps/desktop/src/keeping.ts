// Keeping the open tabs in the personal folder while they are written, so that they come back when
// the app starts again. The core writes them; here is only when.

/** What is written is kept this long after it at the most, in milliseconds. */
export const KEPT_IN = 1000;
/** The window waits this long at the most for its tabs to be kept before it asks. */
export const CLOSES_IN = 3000;

/** Calls `keep` a while after what it keeps has changed, one call at a time. Each call keeps
 *  things as they are when it starts, so the last one always knows best. */
export class Keeper<T> {
  readonly #keep: () => Promise<T>;
  readonly #wait: number;
  #timer: ReturnType<typeof setTimeout> | null = null;
  #last: Promise<unknown> = Promise.resolve();

  constructor(keep: () => Promise<T>, wait = KEPT_IN) {
    this.#keep = keep;
    this.#wait = wait;
  }

  /** Something changed. More changes do not put it off. */
  changed(): void {
    this.#timer ??= setTimeout(() => void this.now().catch(() => undefined), this.#wait);
  }

  /** Keeps things as they are now, without waiting. */
  now(): Promise<T> {
    if (this.#timer !== null) clearTimeout(this.#timer);
    this.#timer = null;
    const next = this.#last.then(this.#keep, this.#keep);
    this.#last = next;
    return next;
  }
}

/** What `asked` answers, or `null` when it takes longer than `limit`. */
export async function within<T>(asked: Promise<T>, limit: number): Promise<T | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((resolve) => {
    timer = setTimeout(() => resolve(null), limit);
  });
  try {
    return await Promise.race([asked, late]);
  } finally {
    clearTimeout(timer);
  }
}
