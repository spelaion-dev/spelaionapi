// What the form of a cookie has. What it can be is the core's to say, when it is saved.
import type { CookieItem, CookieWrittenItem } from "./bindings";

export const NEW_COOKIE: CookieWrittenItem = { name: "", value: "", domain: "", andBelow: false, path: "/", secure: false, httpOnly: false, expires: null };

export function cookieForm({ name, domain, andBelow, path, secure, httpOnly, expires }: CookieItem, value: string): CookieWrittenItem {
  return { name, value, domain, andBelow, path, secure, httpOnly, expires: expires ?? null };
}

/** A time as a field for a date has it, with the hour of this computer: `2027-01-15T08:01:00`. */
export function dateField(at: number | null | undefined): string {
  if (at == null) return "";
  const date = new Date(at);
  const two = (number: number) => String(number).padStart(2, "0");
  const day = [String(date.getFullYear()).padStart(4, "0"), two(date.getMonth() + 1), two(date.getDate())].join("-");
  return `${day}T${[date.getHours(), date.getMinutes(), date.getSeconds()].map(two).join(":")}`;
}

/** The time that a field for a date has; `null` when it is empty. */
export function dateOf(text: string): number | null {
  const at = new Date(text).getTime();
  return Number.isNaN(at) ? null : at;
}

/** The ones whose name or place has `text`, whatever its case. */
export function cookiesWith(cookies: readonly CookieItem[], text: string): readonly CookieItem[] {
  const wanted = text.trim().toLowerCase();
  return cookies.filter(({ name, domain, path }) => name.toLowerCase().includes(wanted) || `${domain}${path}`.toLowerCase().includes(wanted));
}
