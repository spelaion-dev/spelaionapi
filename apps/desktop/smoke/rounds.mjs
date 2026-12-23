// Times what must be quick on a computer that is also doing other things, as CI's are: they only
// ever make it slower, now and then. So a round that is over its limit is measured again, and of
// each thing the quickest time counts. What is slow by itself is slow in every round, and fails.
import { setTimeout as sleep } from "node:timers/promises";

/** The middle of `times`: half of them took less. */
export function middleOf(times) {
  const sorted = [...times].sort((a, b) => a - b);
  const half = sorted.length / 2;
  return (sorted[Math.ceil(half) - 1] + sorted[Math.floor(half)]) / 2;
}

/** Measures with `measure`, which times the same things in the same order each time it is called,
 *  until the middle of their quickest times is under `limit`, or `rounds` times. The rounds are
 *  `pause` ms apart: what slows a computer down lasts longer than one of them.
 *
 *  Returns that middle, over the limit if it never was under it, and the times of every round. */
export async function quickest(measure, { limit, rounds, pause = 1_000 }) {
  const times = [];
  for (;;) {
    times.push(await measure());
    const middle = middleOf(times[0].map((_, at) => Math.min(...times.map((round) => round[at]))));
    if (middle < limit || times.length === rounds) return { middle, times };
    await sleep(pause);
  }
}
