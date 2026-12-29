// Sizes and times as the interface writes them: the number as its language does, and the unit's
// symbol, which is the same in all of them.

const SIZES = ["B", "kB", "MB", "GB"] as const;

function written(value: number, symbol: string, language: string, digits: number): string {
  return `${new Intl.NumberFormat(language, { maximumFractionDigits: digits }).format(value)}\u00a0${symbol}`;
}

/** `bytes` in the largest unit that keeps it over 1, by thousands. */
export function sizeText(bytes: number, language: string): string {
  let at = 0;
  let value = bytes;
  while (value >= 1000 && at < SIZES.length - 1) {
    value /= 1000;
    at += 1;
  }
  return written(value, SIZES[at] ?? SIZES[0], language, 1);
}

/** When something was, in milliseconds since 1970, in the time of this computer. */
export function whenText(at: number, language: string): string {
  return new Intl.DateTimeFormat(language, { dateStyle: "short", timeStyle: "medium" }).format(at);
}

/** The hour of the day that something was. */
export function hourText(at: number, language: string): string {
  return new Intl.DateTimeFormat(language, { timeStyle: "medium" }).format(at);
}

/** The day that something was: its year is said when it is not the one of `now`. */
export function dayText(at: number, now: number, language: string): string {
  const year = new Date(at).getFullYear() === new Date(now).getFullYear() ? undefined : "numeric";
  return new Intl.DateTimeFormat(language, { weekday: "long", day: "numeric", month: "long", year }).format(at);
}

/** The same, in the time that is the same for everybody. */
export function utcText(at: number, language: string): string {
  return new Intl.DateTimeFormat(language, { dateStyle: "medium", timeStyle: "long", timeZone: "UTC" }).format(at);
}

export function timeText(milliseconds: number, language: string): string {
  if (milliseconds < 1000) return written(milliseconds, "ms", language, milliseconds < 10 ? 1 : 0);
  return written(milliseconds / 1000, "s", language, 1);
}
