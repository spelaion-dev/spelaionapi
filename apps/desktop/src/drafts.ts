// The open tabs: requests being written that no file has yet. A draft lives in the page, since
// it is what the person types; a response's body never does (AGENTS.md).

import { type Address, pathNames, type Row } from "./address.ts";
import type { DraftItem, TextKindItem } from "./bindings";

/** What is written in a request's tab, as typed. */
export type Written = Address & {
  readonly method: string;
  readonly headers: readonly Row[];
  readonly body: DraftBody;
};

/** A body as text; none goes when it is `"none"`, which keeps what was written, or empty. */
export type DraftBody = { readonly kind: BodyKind; readonly text: string };
export type BodyKind = TextKindItem | "none";

/** The kinds of body the page offers, in order. */
export const BODY_KINDS = ["json", "xml", "text", "none"] as const satisfies readonly BodyKind[];

export type Draft = Written & {
  readonly id: number;
  /** The number in its name, "New request 2": the lowest free one when it was opened. */
  readonly number: number;
};

/** The methods the page offers. */
export const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] as const;

export type Tabs = {
  readonly tabs: readonly Draft[];
  /** The tab in front; `null` only while there is none. */
  readonly active: number | null;
  readonly nextId: number;
};

export const NO_TABS: Tabs = { tabs: [], active: null, nextId: 1 };

const BLANK: Written = { method: METHODS[0], address: "", query: [], path: {}, headers: [], body: { kind: "json", text: "" }, nextRow: 1 };

/** A new draft, in front, at the end of the strip. */
export function opened(tabs: Tabs): Tabs {
  const taken = new Set(tabs.tabs.map((tab) => tab.number));
  let number = 1;
  while (taken.has(number)) number += 1;
  const id = tabs.nextId;
  return { tabs: [...tabs.tabs, { ...BLANK, id, number }], active: id, nextId: id + 1 };
}

export function activated(tabs: Tabs, id: number): Tabs {
  return tabs.tabs.some((tab) => tab.id === id) ? { ...tabs, active: id } : tabs;
}

/** With tab `id` as `write` leaves it. It is given what the tab has by then. */
export function edited(tabs: Tabs, id: number, write: (now: Written) => Partial<Written>): Tabs {
  return { ...tabs, tabs: tabs.tabs.map((tab) => (tab.id === id ? { ...tab, ...write(tab) } : tab)) };
}

/** With a header changed; `id` can be `nextRow`, for a new one at the end. */
export function withHeader(now: Written, id: number, change: Partial<Omit<Row, "id">>): Partial<Written> {
  if (now.headers.some((row) => row.id === id)) return { headers: now.headers.map((row) => (row.id === id ? { ...row, ...change } : row)) };
  return { headers: [...now.headers, { id, name: "", value: "", enabled: true, ...change }], nextRow: id + 1 };
}

export function withoutHeader(now: Written, id: number): Partial<Written> {
  return { headers: now.headers.filter((row) => row.id !== id) };
}

/** Whether a row has something written. */
export function isWritten(row: Row): boolean {
  return row.name !== "" || row.value !== "";
}

/** Whether a body goes with the request. */
export function hasBody({ kind, text }: DraftBody): boolean {
  return kind !== "none" && text !== "";
}

/** What the core is asked to send. */
export function draftItem({ method, address, path, headers, body: { kind, text } }: Written): DraftItem {
  return {
    method,
    address,
    // The values of names that are not in the address any more stay here.
    path: Object.fromEntries(pathNames(address).map((name) => [name, path[name] ?? ""])),
    headers: headers.map(({ name, value, enabled }) => ({ name, value, enabled })),
    body: kind === "none" ? null : { kind, text },
  };
}

/** Without the tabs `ids`; when the one in front goes, the next one after it takes its place,
 *  or the last. */
export function closed(tabs: Tabs, ids: readonly number[]): Tabs {
  const gone = new Set(ids);
  const left = tabs.tabs.filter((tab) => !gone.has(tab.id));
  if (tabs.active === null || !gone.has(tabs.active)) return { ...tabs, tabs: left };
  const at = tabs.tabs.findIndex((tab) => tab.id === tabs.active);
  const after = tabs.tabs.slice(at).find((tab) => !gone.has(tab.id));
  return { ...tabs, tabs: left, active: (after ?? left[left.length - 1])?.id ?? null };
}

/** Tab `id` moved to position `to` (counted after it is taken out). */
export function moved(tabs: Tabs, id: number, to: number): Tabs {
  const tab = tabs.tabs.find((one) => one.id === id);
  if (tab === undefined) return tabs;
  const rest = tabs.tabs.filter((one) => one.id !== id);
  const at = Math.max(0, Math.min(to, rest.length));
  return { ...tabs, tabs: [...rest.slice(0, at), tab, ...rest.slice(at)] };
}

/** The tab after or before the one in front, going round. */
export function cycled(tabs: Tabs, step: 1 | -1): Tabs {
  const at = tabs.tabs.findIndex((tab) => tab.id === tabs.active);
  if (at < 0) return tabs;
  const next = tabs.tabs[(at + step + tabs.tabs.length) % tabs.tabs.length];
  return next ? { ...tabs, active: next.id } : tabs;
}

/** The tabs among `ids` whose text closing would lose: closing them asks first. */
export function unsaved(tabs: Tabs, ids: readonly number[]): readonly Draft[] {
  const holds = (tab: Draft) => tab.address !== "" || tab.body.text !== "" || [...tab.query, ...tab.headers].some(isWritten);
  return tabs.tabs.filter((tab) => ids.includes(tab.id) && holds(tab));
}
