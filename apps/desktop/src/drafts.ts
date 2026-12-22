// The open tabs: requests being written, that a file has or not yet. A draft lives in the page,
// since it is what the person types; a response's body never does (AGENTS.md).

import { type Address, addressOf, partsOf, pathNames, type Row } from "./address.ts";
import type { ChangedItem_Serialize as ChangedItem, DraftItem, EditedItem_Serialize as EditedItem, OpenedItem_Serialize as OpenedItem, RowItem_Serialize as RowItem, ShownItem, TextKindItem, TreeItemItem } from "./bindings";
import { idAfter } from "./tree.ts";

/** What is written in a request's tab, as typed. */
export type Written = Address & {
  readonly method: string;
  readonly headers: readonly Row[];
  readonly body: DraftBody;
};

/** A body as text; none goes when it is `"none"`, which keeps what was written, or empty. One
 *  that is `"asItWas"` is the file's, of a type that a tab cannot edit yet. */
export type DraftBody = {
  readonly kind: BodyKind;
  readonly text: string;
  /** Its file can say that a `{{` in it is no variable. */
  readonly variables: boolean;
};
export type BodyKind = TextKindItem | "none" | "asItWas";

/** The kinds of body the page offers, in order. */
export const BODY_KINDS = ["json", "xml", "text", "none"] as const satisfies readonly BodyKind[];

/** Where a tab's request is. */
export type Place =
  /** In no file yet. `number` is the one in its name, "New request 2": the lowest free one when
   *  it was opened. `folder` is the one it was opened in: it is sent with what that gives. */
  | { readonly kind: "new"; readonly number: number; readonly folder: string | null }
  /** In the file of `request`. `was` is what the tab had when the file said the same, and
   *  `version` is the core's name for that. */
  | { readonly kind: "saved"; readonly request: string; readonly name: string; readonly version: number; readonly was: EditedItem };

export type Draft = Written & {
  readonly id: number;
  readonly place: Place;
  /** Counts the times that its file was read again: its editor starts again with each. */
  readonly reading: number;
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

const BLANK: Written = { method: METHODS[0], address: "", query: [], path: {}, headers: [], body: { kind: "json", text: "", variables: true }, nextRow: 1 };

/** A new draft, in front, at the end of the strip; for the folder `folder`, or for none. */
export function opened(tabs: Tabs, folder: string | null = null): Tabs {
  const taken = new Set(tabs.tabs.map(({ place }) => (place.kind === "new" ? place.number : 0)));
  let number = 1;
  while (taken.has(number)) number += 1;
  const id = tabs.nextId;
  return { tabs: [...tabs.tabs, { ...BLANK, id, place: { kind: "new", number, folder }, reading: 0 }], active: id, nextId: id + 1 };
}

/** The tab that shows the saved request `request`. */
export function tabOf(tabs: Tabs, request: string): Draft | undefined {
  return tabs.tabs.find(({ place }) => place.kind === "saved" && place.request === request);
}

function writtenIn({ method, url, query, path, headers, body }: EditedItem): Written {
  const address = addressOf(url, query, Object.fromEntries(Object.entries(path).map(([name, value]) => [name, value ?? ""])));
  const { nextRow } = address;
  const text = { text: "", variables: true };
  return {
    ...address,
    method,
    headers: headers.map(({ name, value, enabled, description }, at) => ({ id: nextRow + at, name, value: value ?? "", enabled, description })),
    body:
      body.type === "text" ? { kind: body.kind, text: body.text, variables: body.variables } : body.type === "asItWas" ? { kind: "asItWas", ...text } : { kind: "json", ...text },
    nextRow: nextRow + headers.length,
  };
}

/** With the tab of a saved request in front, as its file has it. One that is open already takes
 *  what the file says when `over`, or when nothing in it would be lost. */
export function shown(tabs: Tabs, { id: request, name, version, edited: says }: OpenedItem, over = false): Tabs {
  const found = tabOf(tabs, request);
  if (found !== undefined && !over && isChanged(found)) return { ...tabs, active: found.id };
  const written = writtenIn(says);
  const place: Place = { kind: "saved", request, name, version, was: editedItem(written) };
  const id = found?.id ?? tabs.nextId;
  const tab: Draft = { ...written, id, place, reading: (found?.reading ?? 0) + 1 };
  if (found === undefined) return { tabs: [...tabs.tabs, tab], active: id, nextId: id + 1 };
  return { ...tabs, tabs: tabs.tabs.map((one) => (one.id === id ? tab : one)), active: id };
}

/** As `shown`, without bringing it to the front. */
export function readAgain(tabs: Tabs, item: OpenedItem, over = false): Tabs {
  return tabOf(tabs, item.id) === undefined ? tabs : { ...shown(tabs, item, over), active: tabs.active };
}

/** Once tab `id` was saved: `sent` is what it had then, and it may have more by now. */
export function saved(tabs: Tabs, id: number, { id: request, name, version }: OpenedItem, sent: EditedItem): Tabs {
  return withPlace(tabs, (tab) => (tab.id === id ? { kind: "saved", request, name, version, was: sent } : tab.place));
}

function withPlace(tabs: Tabs, place: (tab: Draft) => Place): Tabs {
  return { ...tabs, tabs: tabs.tabs.map((tab) => ({ ...tab, place: place(tab) })) };
}

/** With the names that the saved requests have now, by their id. */
export function named(tabs: Tabs, nameOf: (request: string) => string | undefined): Tabs {
  const same = tabs.tabs.every(({ place }) => place.kind === "new" || (nameOf(place.request) ?? place.name) === place.name);
  if (same) return tabs;
  return withPlace(tabs, ({ place }) => (place.kind === "new" ? place : { ...place, name: nameOf(place.request) ?? place.name }));
}

/** Once `item` has another id, `to`. */
export function relocated(tabs: Tabs, item: TreeItemItem, to: string): Tabs {
  return withPlace(tabs, ({ place }) => {
    if (place.kind === "saved") return { ...place, request: idAfter(item, "request", place.request, to) };
    return { ...place, folder: place.folder === null ? null : idAfter(item, "folder", place.folder, to) };
  });
}

/** What the core is asked about: the saved requests that tabs show. */
export function shownItems(tabs: Tabs): ShownItem[] {
  return tabs.tabs.flatMap(({ place }) => (place.kind === "saved" ? [{ id: place.request, version: place.version }] : []));
}

/** What the file of a tab's request is now, when it is not what the tab was given. */
export function changeOf({ place }: Draft, changed: readonly ChangedItem[]): ChangedItem["now"] | null {
  if (place.kind === "new") return null;
  return changed.find(({ id }) => id === place.request)?.now ?? null;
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
  return { headers: [...now.headers, { id, name: "", value: "", enabled: true, description: null, ...change }], nextRow: id + 1 };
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
  return kind === "asItWas" || (kind !== "none" && text !== "");
}

/** The values of the names in the address: those of names that are not there any more stay in
 *  the tab. */
function pathItem({ address, path }: Written): Record<string, string> {
  return Object.fromEntries(pathNames(address).map((name) => [name, path[name] ?? ""]));
}

function bodyItem({ kind, text, variables }: DraftBody): EditedItem["body"] {
  switch (kind) {
    case "none":
    case "asItWas":
      return { type: kind };
    case "json":
    case "xml":
    case "text":
      return { type: "text", kind, text, variables };
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** The folder a tab's request is in, or was opened in. */
export function folderOf(place: Place): string | null {
  return place.kind === "new" ? place.folder : place.request.slice(0, place.request.lastIndexOf("/"));
}

/** What the core is asked to send. */
export function draftItem(draft: Draft): DraftItem {
  const { method, address, headers, body, place } = draft;
  return {
    method,
    address,
    path: pathItem(draft),
    headers: headers.map(({ name, value, enabled }) => ({ name, value, enabled })),
    body: bodyItem(body),
    folder: folderOf(place),
    saved: place.kind === "saved" ? place.request : null,
  };
}

/** What the core is asked to save. */
export function editedItem(written: Written): EditedItem {
  return {
    method: written.method,
    ...partsOf(written),
    path: pathItem(written),
    headers: written.headers.filter(isWritten).map(({ name, value, enabled, description }) => ({ name, value, enabled, description })),
    body: bodyItem(written.body),
  };
}

function sameRows(some: readonly RowItem[], others: readonly RowItem[]): boolean {
  const same = (a: RowItem, b: RowItem | undefined) => a.name === b?.name && a.value === b.value && a.enabled === b.enabled && a.description === b.description;
  return some.length === others.length && some.every((row, at) => same(row, others[at]));
}

/** A body with nothing written is none. */
function sameBody(one: EditedItem["body"], other: EditedItem["body"]): boolean {
  const none = (body: EditedItem["body"]) => body.type === "none" || (body.type === "text" && body.text === "");
  if (none(one) || none(other)) return none(one) && none(other);
  if (one.type !== "text" || other.type !== "text") return one.type === other.type;
  return one.kind === other.kind && one.variables === other.variables && one.text === other.text;
}

/** Whether a tab has something that no file has. */
export function isChanged(tab: Draft): boolean {
  if (tab.place.kind === "new") return tab.address !== "" || tab.body.text !== "" || [...tab.query, ...tab.headers].some(isWritten);
  const { was } = tab.place;
  const now = editedItem(tab);
  const names = Object.keys(now.path);
  return !(
    now.method === was.method &&
    now.url === was.url &&
    names.length === Object.keys(was.path).length &&
    names.every((name) => now.path[name] === was.path[name]) &&
    sameRows(now.query, was.query) &&
    sameRows(now.headers, was.headers) &&
    sameBody(now.body, was.body)
  );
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

/** The tabs among `ids` that hold something closing would lose: closing them asks first. What a
 *  tab shows of a file that is `gone` is only there. */
export function unsaved(tabs: Tabs, ids: readonly number[], changed: readonly ChangedItem[] = []): readonly Draft[] {
  return tabs.tabs.filter((tab) => ids.includes(tab.id) && (isChanged(tab) || changeOf(tab, changed)?.kind === "gone"));
}
