// The list of what agents asked for, as it is read, and read again (`useCalls.ts`).

/** What a call is known by. Its number alone is not enough: if the audit is deleted, the new one starts
 *  to count again. */
type Known = { readonly id: number; readonly at: number };

/** Some calls, the last one first, and whether there are older ones. */
export type CallsPage<Call> = { readonly calls: readonly Call[]; readonly more: boolean };

const isSame = (one: Known, other: Known) => one.id === other.id && one.at === other.at;

/** `last`, the last ones that there are now, with the older ones that `before` had already read. If
 *  so many came that some between the two were not read, only `last`. */
export function readAgain<Call extends Known>(last: CallsPage<Call>, before: CallsPage<Call> | null): CallsPage<Call> {
  const end = last.calls[last.calls.length - 1];
  if (before === null || end === undefined || !before.calls.some((one) => isSame(one, end))) return last;
  const older = before.calls.filter(({ id }) => id < end.id);
  return older.length === 0 ? last : { calls: [...last.calls, ...older], more: before.more };
}

type Read<Call, Problem> =
  | { readonly status: "ok"; readonly data: CallsPage<Call> }
  | { readonly status: "error"; readonly error: Problem };

export type CallsReader = {
  /** Reads the last ones again. The older ones that were read stay, and so do the ones on their way. */
  readonly refresh: () => void;
  /** Reads the ones that go after the last one of the list. */
  readonly older: () => void;
  /** Nothing is shown after this. */
  readonly stop: () => void;
};

/** Reads the calls with `list`, which gives the ones before a number, and shows them all each time. */
export function callsReader<Call extends Known, Problem>(
  list: (before: number | null) => Promise<Read<Call, Problem>>,
  show: (page: CallsPage<Call>) => void,
  fail: (problem: Problem) => void,
): CallsReader {
  let page: CallsPage<Call> | null = null;
  /** Counts the times that the last ones are asked for: an answer that comes late changes nothing. */
  let turn = 0;
  let isOver = false;
  const showing = (next: CallsPage<Call>) => {
    page = next;
    show(next);
  };
  const refresh = () => {
    turn += 1;
    const own = turn;
    void list(null).then((read) => {
      if (isOver || own !== turn) return;
      if (read.status === "error") fail(read.error);
      else showing(readAgain(read.data, page));
    });
  };
  return {
    refresh,
    older: () => {
      const end = page?.calls[page.calls.length - 1];
      if (end === undefined) return;
      // The last one is read again with them: it says that they are of the same audit.
      void list(end.id + 1).then((read) => {
        const last = page?.calls[page.calls.length - 1];
        // They go under that one, and it may not be the last one any more.
        if (isOver || page === null || last === undefined || !isSame(last, end)) return;
        if (read.status === "error") {
          fail(read.error);
          return;
        }
        const [first, ...older] = read.data.calls;
        // It was deleted, and these are of a new one.
        if (first === undefined || !isSame(first, end)) refresh();
        else showing({ calls: [...page.calls, ...older], more: read.data.more });
      });
    },
    stop: () => {
      isOver = true;
    },
  };
}
