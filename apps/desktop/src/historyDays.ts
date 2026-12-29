// The history by days, as this computer's clock counts them.

/** What a day is called: only the last two have a name. */
export type Day = { readonly kind: "today" } | { readonly kind: "yesterday" } | { readonly kind: "before"; readonly at: number };

export type DayOf<Sent> = {
  /** The same whatever is sent or deleted in it. */
  readonly key: string;
  readonly day: Day;
  readonly sends: readonly Sent[];
};

/** Midnight of the day that is `ago` days before the one of `at`. A day is not always 24 hours. */
function startOf(at: number, ago = 0): number {
  const date = new Date(at);
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() - ago).getTime();
}

function dayOf(at: number, now: number): Day {
  const start = startOf(at);
  if (start === startOf(now)) return { kind: "today" };
  return start === startOf(now, 1) ? { kind: "yesterday" } : { kind: "before", at: start };
}

/** `sends` by the day of each, in the order that they come in. A clock that was put back can have
 *  the same day twice. */
export function byDay<Sent extends { readonly at: number }>(sends: readonly Sent[], now: number): readonly DayOf<Sent>[] {
  const days: { readonly start: number; readonly key: string; readonly day: Day; readonly sends: Sent[] }[] = [];
  for (const sent of sends) {
    const start = startOf(sent.at);
    const last = days[days.length - 1];
    if (last?.start === start) last.sends.push(sent);
    else {
      const again = days.filter((one) => one.start === start).length;
      days.push({ start, key: `${start}-${again}`, day: dayOf(sent.at, now), sends: [sent] });
    }
  }
  return days;
}
