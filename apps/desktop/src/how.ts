// How a send goes, besides how long it may take, as it is chosen and typed in a tab: how many
// redirects may be a text that is no number yet.
import type { HowSentItem_Serialize as HowSentItem, OnlyHttpItem } from "./bindings";
import { wholeNumber } from "./settings.ts";

/** What is done or not. `inherit`: what its folder says. */
export type Choice = "inherit" | "yes" | "no";
export const CHOICES = ["inherit", "yes", "no"] as const satisfies readonly Choice[];
/** What is done or not in a send, each inherited on its own. */
export type YesOrNo = "followRedirects" | "sendCookies" | "acceptCookies";
export type HttpChoice = "inherit" | OnlyHttpItem;
export const HTTP_CHOICES = ["inherit", "http1", "http2"] as const satisfies readonly HttpChoice[];

export type How = Readonly<Record<YesOrNo, Choice>> & {
  /** What is typed. Empty: what its folder says. */
  readonly maxRedirects: string;
  readonly httpVersion: HttpChoice;
};

export const NO_HOW: How = { followRedirects: "inherit", maxRedirects: "", httpVersion: "inherit", sendCookies: "inherit", acceptCookies: "inherit" };
/** The redirects that a file can say that are followed. */
export const REDIRECTS = { min: 1, max: 50 } as const;
/** What the core is given for a text that is no number of them: it saves nothing with it, and sends
 *  nothing. */
const NO_NUMBER = 0;

function mostOf(text: string): number | null {
  if (text.trim() === "") return null;
  const checked = wholeNumber(text, REDIRECTS.min, REDIRECTS.max);
  return "problem" in checked ? NO_NUMBER : checked.value;
}

/** Whether something is typed that is no number of redirects. */
export function isNoNumberOfRedirects(text: string): boolean {
  return mostOf(text) === NO_NUMBER;
}

export function howItem({ followRedirects, maxRedirects, httpVersion, sendCookies, acceptCookies }: How): HowSentItem {
  const said = (choice: Choice) => (choice === "inherit" ? null : choice === "yes");
  return {
    followRedirects: said(followRedirects),
    maxRedirects: mostOf(maxRedirects),
    httpVersion: httpVersion === "inherit" ? null : httpVersion,
    sendCookies: said(sendCookies),
    acceptCookies: said(acceptCookies),
  };
}

export function writtenHow({ followRedirects, maxRedirects, httpVersion, sendCookies, acceptCookies }: HowSentItem): How {
  const choice = (said: boolean | null): Choice => (said === null ? "inherit" : said ? "yes" : "no");
  return {
    followRedirects: choice(followRedirects),
    maxRedirects: maxRedirects === null ? "" : String(maxRedirects),
    httpVersion: httpVersion ?? "inherit",
    sendCookies: choice(sendCookies),
    acceptCookies: choice(acceptCookies),
  };
}

/** Whether nothing of it is written: all is as its folder says. */
export function isAsItsFolder(how: How): boolean {
  return Object.values(howItem(how)).every((said) => said === null);
}

export function isSameHow(one: HowSentItem, other: HowSentItem): boolean {
  return (
    one.followRedirects === other.followRedirects &&
    one.maxRedirects === other.maxRedirects &&
    one.httpVersion === other.httpVersion &&
    one.sendCookies === other.sendCookies &&
    one.acceptCookies === other.acceptCookies
  );
}
