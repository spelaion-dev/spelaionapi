// How long a send may take, as it is typed in a tab: a text that may be no time yet.
import type { TimesItem_Serialize as TimesItem } from "./bindings";
import { wholeNumber } from "./settings.ts";

/** Each limit of a send, in seconds: to open the connection, and of the whole of it. */
export const SEND_TIMES = ["connect", "whole"] as const satisfies readonly (keyof TimesItem)[];
export type SendTime = (typeof SEND_TIMES)[number];
/** What is typed for each one. Empty: what its folder says. */
export type Times = Readonly<Record<SendTime, string>>;

export const NO_TIMES: Times = { connect: "", whole: "" };
/** The seconds that a file can say. */
const SECONDS = { min: 1, max: 4_294_967_295 } as const;
/** What the core is given for a text that is no time: it saves nothing with it, and sends nothing. */
const NOT_A_TIME = 0;

export function secondsOf(text: string): number | null {
  if (text.trim() === "") return null;
  const checked = wholeNumber(text, SECONDS.min, SECONDS.max);
  return "problem" in checked ? NOT_A_TIME : checked.value;
}

/** Whether something is typed that is no time. */
export function isNoTime(text: string): boolean {
  return secondsOf(text) === NOT_A_TIME;
}

export function timesItem({ connect, whole }: Times): TimesItem {
  return { connect: secondsOf(connect), whole: secondsOf(whole) };
}

export function writtenTimes({ connect, whole }: TimesItem): Times {
  const text = (seconds: number | null) => (seconds === null ? "" : String(seconds));
  return { connect: text(connect), whole: text(whole) };
}
