// The list of what agents asked for, when it is read again (`useCalls.ts`).

/** Some calls, the last one first, and whether there are older ones. */
export type CallsPage<Call> = { readonly calls: readonly Call[]; readonly more: boolean };

/** `last`, the last ones that there are now, with the older ones that `before` had already read. If
 *  so many came that some between the two were not read, only `last`. */
export function readAgain<Call extends { readonly id: number }>(last: CallsPage<Call>, before: CallsPage<Call> | null): CallsPage<Call> {
  const end = last.calls[last.calls.length - 1];
  if (before === null || end === undefined || !before.calls.some(({ id }) => id === end.id)) return last;
  const older = before.calls.filter(({ id }) => id < end.id);
  return older.length === 0 ? last : { calls: [...last.calls, ...older], more: before.more };
}
