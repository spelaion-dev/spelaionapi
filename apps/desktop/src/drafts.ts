// The open tabs: requests being written, that a file has or not yet. A draft lives in the page,
// since it is what the person types; a response's body never does (AGENTS.md).

import { type Address, addressOf, partsOf, pathNames, type Row, withAddress } from "./address.ts";
import type {
  AuthItem_Serialize as AuthItem,
  BodyKeptItem,
  ChangedItem_Serialize as ChangedItem,
  ClosedItem_Serialize as ClosedItem,
  DraftItem,
  EditedItem_Serialize as EditedItem,
  NamedFileItem,
  OpenedItem_Serialize as OpenedItem,
  OpenTabItem_Serialize as OpenTabItem,
  PastedItem_Serialize as PastedItem,
  PastItem_Serialize as PastItem,
  RelocatedItem_Serialize as RelocatedItem,
  ReopenedItem_Serialize as ReopenedItem,
  RestoredItem_Serialize as RestoredItem,
  RowItem_Serialize as RowItem,
  SavedNewItem_Serialize as SavedNewItem,
  ShownItem,
  TextKindItem,
  TreeItemItem,
} from "./bindings";
import { NO_TIMES, type Times, timesItem, writtenTimes } from "./times.ts";
import { idAfter, keyOf } from "./tree.ts";

/** What is written in a request's tab, as typed. */
export type Written = Address & {
  readonly method: string;
  readonly headers: readonly Row[];
  readonly auth: DraftAuth;
  readonly body: DraftBody;
  readonly redirects: Redirects;
  readonly times: Times;
  /** Its documentation, in Markdown; empty for none. */
  readonly description: string;
};

/** Whether redirects are followed. `inherit`: what its folder says. */
export type Redirects = "inherit" | "follow" | "stay";
export const REDIRECTS = ["inherit", "follow", "stay"] as const satisfies readonly Redirects[];

/** How a request says who sends it, with what is written for each kind: changing the kind loses
 *  nothing of the others. */
export type DraftAuth = {
  readonly kind: AuthKind;
  readonly username: string;
  readonly password: string;
  readonly token: string;
  readonly keyName: string;
  readonly keyValue: string;
  readonly place: KeyPlace;
  readonly accessKey: string;
  readonly secretKey: string;
  readonly sessionToken: string;
  readonly region: string;
  readonly service: string;
};
/** `inherit`: what its folder says. */
export type AuthKind = "inherit" | AuthItem["type"];
export type KeyPlace = Extract<AuthItem, { type: "apiKey" }>["place"];
export const AUTH_KINDS = ["inherit", "none", "basic", "bearer", "apiKey", "aws"] as const satisfies readonly AuthKind[];

/** What is written for each kind of body: changing the kind loses nothing of the others. */
export type DraftBody = {
  readonly kind: BodyKind;
  /** Of a JSON, an XML or a text, when it is not `fromFile`. */
  readonly text: string;
  /** The document of a GraphQL, when it is not `fromFile`. */
  readonly query: string;
  /** Its variables, a JSON, and which of its operations runs; empty when it is not said. */
  readonly queryVariables: string;
  readonly operation: string;
  /** Its file can say that a `{{` in it is no variable. */
  readonly variables: boolean;
  /** Whether a JSON, an XML, a text or the document of a GraphQL is what `file` has. */
  readonly fromFile: boolean;
  /** The body's file, named from the request's folder or by its whole path. */
  readonly file: string;
  /** Of a form. */
  readonly fields: readonly Row[];
  readonly parts: readonly PartRow[];
};
export type BodyKind = TextKindItem | "graphql" | "form" | "multipart" | "file" | "none";

/** A part of a body in parts. */
export type PartRow = Row & {
  /** Whether it is `file`, and not its value. */
  readonly isFile: boolean;
  readonly file: string;
  /** What it says it is; empty for what it usually is. */
  readonly contentType: string;
};

/** The kinds of body the page offers, in order. */
export const BODY_KINDS = ["json", "xml", "text", "graphql", "form", "multipart", "file", "none"] as const satisfies readonly BodyKind[];

/** Whether a body of this kind is a text, and nothing else. */
export function isText(kind: BodyKind): kind is TextKindItem {
  return kind === "json" || kind === "xml" || kind === "text";
}

/** Whether a body of this kind has a text that is written in the request or is in a file. */
export function canBeInFile(kind: BodyKind): boolean {
  return isText(kind) || kind === "graphql";
}

/** Where a tab's request is. */
export type Place =
  /** In no file yet. `number` is the one in its name, "New request 2": the lowest free one when
   *  it was opened. `folder` is the one it was opened in: it is sent with what that gives. */
  | { readonly kind: "new"; readonly number: number; readonly folder: string | null }
  /** In the file of `request`. `was` is what the tab had when the file said the same, and
   *  `version` is the core's name for that. `credentials` are the headers and parameters whose
   *  credential is in the file as text. */
  | { readonly kind: "saved"; readonly request: string; readonly name: string; readonly version: number; readonly credentials: readonly string[]; readonly was: EditedItem };

/** What a cURL command had and its request does not, or has in another way. */
export type PastedReport = Pick<PastedItem, "shell" | "leftOut" | "variables"> & {
  /** The files that it takes from this computer when it is sent. */
  readonly files: readonly string[];
};

export type Draft = Written & {
  readonly id: number;
  readonly place: Place;
  /** Before the others, and left open when those are closed. */
  readonly pinned: boolean;
  /** Counts the times that its file was read again: its editor starts again with each. */
  readonly reading: number;
  /** Of the command it was made from, until the person closes it. */
  readonly pasted: PastedReport | null;
  /** What it had when the app ended and was not kept, by its name, until the person closes that. */
  readonly missing: readonly string[];
  /** The send of the history that it was opened from. */
  readonly past: Past | null;
};

/** What a tab says of a send of the history: its answer is asked for apart. */
export type Past = Pick<PastItem, "id" | "at" | "environment" | "withoutBody"> & {
  readonly kept: BodyKeptItem;
  /** What the tab had when it was opened. */
  readonly was: EditedItem;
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

const NO_BODY: DraftBody = { kind: "json", text: "", query: "", queryVariables: "", operation: "", variables: true, fromFile: false, file: "", fields: [], parts: [] };
const NO_AUTH: DraftAuth = { kind: "inherit", username: "", password: "", token: "", keyName: "", keyValue: "", place: "header", accessKey: "", secretKey: "", sessionToken: "", region: "", service: "" };
const BLANK: Written = { method: METHODS[0], address: "", query: [], path: {}, headers: [], auth: NO_AUTH, body: NO_BODY, redirects: "inherit", times: NO_TIMES, description: "", nextRow: 1 };

/** The lowest number that no new request has in its name. */
function freeNumber({ tabs }: Tabs): number {
  const taken = new Set(tabs.map(({ place }) => (place.kind === "new" ? place.number : 0)));
  let number = 1;
  while (taken.has(number)) number += 1;
  return number;
}

/** A new draft, in front, at the end of the strip; for the folder `folder`, or for none. */
export function opened(tabs: Tabs, folder: string | null = null): Tabs {
  const number = freeNumber(tabs);
  const id = tabs.nextId;
  return { tabs: [...tabs.tabs, { ...BLANK, id, place: { kind: "new", number, folder }, pinned: false, reading: 0, pasted: null, missing: [], past: null }], active: id, nextId: id + 1 };
}

/** The files that a body takes from this computer. */
function filesOf(body: EditedItem["body"]): readonly string[] {
  if (body.type === "file" || body.type === "textFile") return [body.file];
  if (body.type === "graphql") return body.file === null ? [] : [body.file];
  return body.type === "multipart" ? body.parts.flatMap(({ file }) => (file === null ? [] : [file])) : [];
}

/** With what a cURL command asks for in the tab `into`, if that is a new one with nothing
 *  written, or else in a tab of its own. It is in front, and nothing is sent. */
export function pasted(tabs: Tabs, item: PastedItem, into: number | null): Tabs {
  const blank = tabs.tabs.find((tab) => tab.id === into && tab.place.kind === "new" && tab.past === null && !isChanged(tab));
  const all = blank === undefined ? opened(tabs) : activated(tabs, blank.id);
  const address = withAddress(BLANK, item.address);
  let { nextRow } = address;
  const row = ({ name, value, enabled, description }: RowItem): Row => ({ id: nextRow++, name, value: value ?? "", enabled, description });
  const written: Written = { ...address, method: item.method, headers: item.headers.map(row), auth: NO_AUTH, body: writtenBody(item.body, row), redirects: "inherit", times: NO_TIMES, description: "", nextRow };
  const { shell, leftOut, variables } = item;
  const report: PastedReport = { shell, leftOut, variables, files: filesOf(item.body) };
  const says = report.leftOut.length + report.variables.length + report.files.length > 0;
  const fill = (tab: Draft): Draft => ({ ...tab, ...written, reading: tab.reading + 1, pasted: says ? report : null });
  return { ...all, tabs: all.tabs.map((tab) => (tab.id === all.active ? fill(tab) : tab)) };
}

/** With the request of a send of the history in a tab of its own, in front. It is a new one, in
 *  the folder that it was in if that is still there: nothing is sent, and no file is changed. */
export function openedAgain(tabs: Tabs, item: PastItem, isThere: (folder: string) => boolean): Tabs {
  const { folder, id, at, environment, withoutBody, kept, missing } = item;
  const all = opened(tabs, folder !== null && isThere(folder) ? folder : null);
  const address = withAddress(BLANK, item.address);
  let { nextRow } = address;
  const row = ({ name, value, enabled, description }: RowItem): Row => ({ id: nextRow++, name, value: value ?? "", enabled, description });
  const path = Object.fromEntries(Object.entries(item.path).map(([name, value]) => [name, value ?? ""]));
  // The history does not say how long it could take, nor has its documentation.
  const written: Written = { ...address, path, method: item.method, headers: item.headers.map(row), auth: writtenAuth(item.auth), body: writtenBody(item.body, row), redirects: writtenRedirects(item.followRedirects), times: NO_TIMES, description: "", nextRow };
  const past: Past = { id, at, environment, withoutBody, kept, was: editedItem(written) };
  return { ...all, tabs: all.tabs.map((tab) => (tab.id === all.active ? { ...tab, ...written, missing, past } : tab)) };
}

/** Without what tab `id` says of the command it was made from, or of what was not kept. */
export function noticeClosed(tabs: Tabs, id: number, notice: "pasted" | "missing"): Tabs {
  const without = notice === "pasted" ? { pasted: null } : { missing: [] };
  return { ...tabs, tabs: tabs.tabs.map((tab) => (tab.id === id ? { ...tab, ...without } : tab)) };
}

/** Whether a text that is pasted in an address is a whole command. */
export function isCurl(text: string): boolean {
  return /^\s*(?:\$\s+)?curl(?:\.exe)?\s/i.test(text);
}

/** The tab that shows the saved request `request`. */
export function tabOf(tabs: Tabs, request: string): Draft | undefined {
  return tabs.tabs.find(({ place }) => place.kind === "saved" && place.request === request);
}

function writtenIn({ method, url, query, path, headers, auth, body, followRedirects, times, description }: EditedItem, others: readonly EditedItem["body"][] = []): Written {
  const address = addressOf(url, query, Object.fromEntries(Object.entries(path).map(([name, value]) => [name, value ?? ""])));
  let { nextRow } = address;
  const row = ({ name, value, enabled, description }: RowItem): Row => ({ id: nextRow++, name, value: value ?? "", enabled, description });
  const written = { ...address, method, headers: headers.map(row), auth: writtenAuth(auth), redirects: writtenRedirects(followRedirects), times: writtenTimes(times), description: description ?? "" };
  const all = others.reduce<DraftBody>((all, other) => ({ ...writtenBody(other, row, all), kind: all.kind }), writtenBody(body, row));
  return { ...written, body: all, nextRow };
}

function writtenRedirects(follow: boolean | null): Redirects {
  if (follow === null) return "inherit";
  return follow ? "follow" : "stay";
}

const redirectsItem = (redirects: Redirects): boolean | null => (redirects === "inherit" ? null : redirects === "follow");

function writtenAuth(auth: AuthItem | null): DraftAuth {
  if (auth === null) return NO_AUTH;
  switch (auth.type) {
    case "none":
      return { ...NO_AUTH, kind: "none" };
    case "basic":
      return { ...NO_AUTH, kind: "basic", username: auth.username, password: auth.password };
    case "bearer":
      return { ...NO_AUTH, kind: "bearer", token: auth.token };
    case "apiKey":
      return { ...NO_AUTH, kind: "apiKey", keyName: auth.name, keyValue: auth.value, place: auth.place };
    case "aws":
      return { ...NO_AUTH, kind: "aws", accessKey: auth.accessKey, secretKey: auth.secretKey, sessionToken: auth.sessionToken ?? "", region: auth.region, service: auth.service };
    default: {
      const unknown: never = auth;
      return unknown;
    }
  }
}

/** A body in a tab, with what `rest` has for the other kinds. */
function writtenBody(body: EditedItem["body"], row: (item: RowItem) => Row, rest: DraftBody = NO_BODY): DraftBody {
  switch (body.type) {
    case "none":
      return { ...rest, kind: "none" };
    case "text":
      return { ...rest, kind: body.kind, text: body.text, variables: body.variables };
    case "textFile":
      return { ...rest, kind: body.kind, fromFile: true, file: body.file };
    case "form":
      return { ...rest, kind: "form", fields: body.fields.map(row) };
    case "multipart":
      return { ...rest, kind: "multipart", parts: body.parts.map((part) => ({ ...row(part), isFile: part.file !== null, file: part.file ?? "", contentType: part.contentType ?? "" })) };
    case "file":
      return { ...rest, kind: "file", file: body.file };
    case "graphql": {
      const { query, file, queryVariables, operation, variables } = body;
      return { ...rest, kind: "graphql", queryVariables, operation, variables, ...(file === null ? { query } : { fromFile: true, file }) };
    }
    default: {
      const unknown: never = body;
      return unknown;
    }
  }
}

/** A saved request's place, with what a tab has when it shows what the file says. */
function placeOf({ id: request, name, version, credentials }: OpenedItem, says: Written): Place {
  return { kind: "saved", request, name, version, credentials, was: editedItem(says) };
}

/** A tab as the core kept it. */
function comingBack({ place, written, missing, pinned }: RestoredItem, id: number): Draft {
  const own = written === null ? null : writtenIn(written.edited, written.others);
  const tab = { id, pinned, reading: 0, pasted: null, missing, past: null };
  switch (place.kind) {
    case "new":
      return { ...(own ?? BLANK), ...tab, place };
    case "saved": {
      const says = writtenIn(place.opened.edited);
      return { ...(own ?? says), ...tab, place: placeOf(place.opened, says) };
    }
    case "lost": {
      // What its file said is not known any more: all that the tab has is only there.
      const { request } = place;
      const name = request.slice(request.lastIndexOf("/") + 1);
      return { ...(own ?? BLANK), ...tab, place: { kind: "saved", request, name, version: 0, credentials: [], was: editedItem(BLANK) } };
    }
    default: {
      const unknown: never = place;
      return unknown;
    }
  }
}

/** With a tab that was closed in front again, where it was. A request is open once: when it is
 *  open already that one comes to the front, and what the closed one had written, if anything,
 *  comes back as a new request. */
export function reopened(tabs: Tabs, { tab: item, at }: ReopenedItem): Tabs {
  const id = tabs.nextId;
  const back = comingBack(item, id);
  const { place } = back;
  const open = place.kind === "saved" ? tabOf(tabs, place.request) : undefined;
  if (open !== undefined && item.written === null) return activated(tabs, open.id);
  const isTaken = open !== undefined || (place.kind === "new" && tabs.tabs.some((tab) => tab.place.kind === "new" && tab.place.number === place.number));
  const tab: Draft = isTaken ? { ...back, place: { kind: "new", number: freeNumber(tabs), folder: folderOf(place) } } : back;
  return moved({ tabs: [...tabs.tabs, tab], active: id, nextId: id + 1 }, id, at);
}

/** What the core is given of the tabs `ids`, which are closed, to open them again. A new one with
 *  nothing written is not. */
export function closedItems(tabs: Tabs, ids: readonly number[], changed: readonly ChangedItem[]): ClosedItem[] {
  const items = openTabItems(tabs, changed);
  return tabs.tabs.flatMap((tab, at) => {
    const item = items[at];
    const isBlank = tab.place.kind === "new" && tab.past === null && !isChanged(tab);
    return item === undefined || isBlank || !ids.includes(tab.id) ? [] : [{ tab: item, at }];
  });
}

/** With another tab like `id` beside it, in front: a new request, in the same folder. */
export function duplicated(tabs: Tabs, id: number): Tabs {
  const at = tabs.tabs.findIndex((tab) => tab.id === id);
  const tab = tabs.tabs[at];
  if (tab === undefined) return tabs;
  const place: Place = { kind: "new", number: freeNumber(tabs), folder: folderOf(tab.place) };
  const copy: Draft = { ...tab, id: tabs.nextId, place, pinned: false, reading: 0, past: null };
  return moved({ tabs: [...tabs.tabs, copy], active: copy.id, nextId: copy.id + 1 }, copy.id, at + 1);
}

/** Tab `id` pinned, after the others that are, or not any more, before the others that are not. */
export function pinned(tabs: Tabs, id: number, isPinned: boolean): Tabs {
  const all = { ...tabs, tabs: tabs.tabs.map((tab) => (tab.id === id ? { ...tab, pinned: isPinned } : tab)) };
  return moved(all, id, all.tabs.filter((tab) => tab.pinned && tab.id !== id).length);
}

/** Where tab `id` can go, asked to go to `to`: the ones that are pinned are always first. */
export function placeFor(tabs: Tabs, id: number, to: number): number {
  const rest = tabs.tabs.filter((tab) => tab.id !== id);
  const pinned = rest.filter((tab) => tab.pinned).length;
  const isPinned = tabs.tabs.some((tab) => tab.id === id && tab.pinned);
  return isPinned ? Math.max(0, Math.min(to, pinned)) : Math.max(pinned, Math.min(to, rest.length));
}

/** The tabs that were open when the app ended, as the core kept them. */
export function restored(items: readonly RestoredItem[]): Tabs {
  const tabs = items.map((item, at) => comingBack(item, at + 1));
  const active = items.findIndex((item) => item.active);
  return { tabs, active: (tabs[active] ?? tabs[tabs.length - 1])?.id ?? null, nextId: tabs.length + 1 };
}

/** What is written for the kinds of body that a request does not have now. */
function otherBodies({ kind, text, query, queryVariables, operation, variables, fromFile, file, fields, parts }: DraftBody): EditedItem["body"][] {
  const others: EditedItem["body"][] = [];
  if (text !== "" && (fromFile || !isText(kind))) others.push({ type: "text", kind: "json", text, variables });
  if (query + queryVariables + operation !== "" && (kind !== "graphql" || (fromFile && query !== ""))) others.push({ type: "graphql", query, file: null, queryVariables, operation, variables });
  if (kind !== "form" && fields.some(isWritten)) others.push({ type: "form", fields: fields.filter(isWritten).map(rowItem) });
  if (kind !== "multipart" && parts.some(isWrittenPart)) others.push({ type: "multipart", parts: parts.filter(isWrittenPart).map(partItem) });
  if (file !== "" && kind !== "file" && !(canBeInFile(kind) && fromFile)) others.push(fromFile ? { type: "textFile", kind: "json", file } : { type: "file", file });
  return others;
}

/** What the core is given to keep of the open tabs. One that only shows its file says so. */
export function openTabItems(tabs: Tabs, changed: readonly ChangedItem[]): OpenTabItem[] {
  const own = new Set(unsaved(tabs, tabs.tabs.map(({ id }) => id), changed));
  return tabs.tabs.map((tab) => {
    const { place } = tab;
    const isNew = place.kind === "new";
    return {
      place: isNew ? { kind: "new", number: place.number, folder: place.folder } : { kind: "saved", shown: { id: place.request, version: place.version } },
      active: tab.id === tabs.active,
      pinned: tab.pinned,
      written: isNew || own.has(tab) ? { edited: editedItem(tab), others: otherBodies(tab.body) } : null,
      missing: [...tab.missing],
    };
  });
}

/** With the tab of a saved request in front, as its file has it. One that is open already takes
 *  what the file says when `over`, or when nothing in it would be lost. */
export function shown(tabs: Tabs, item: OpenedItem, over = false): Tabs {
  const { id: request, edited: says } = item;
  const found = tabOf(tabs, request);
  if (found !== undefined && !over && isChanged(found)) return { ...tabs, active: found.id };
  const written = writtenIn(says);
  const place = placeOf(item, written);
  const id = found?.id ?? tabs.nextId;
  const tab: Draft = { ...written, id, place, pinned: found?.pinned ?? false, reading: (found?.reading ?? 0) + 1, pasted: null, missing: [], past: null };
  if (found === undefined) return { tabs: [...tabs.tabs, tab], active: id, nextId: id + 1 };
  return { ...tabs, tabs: tabs.tabs.map((one) => (one.id === id ? tab : one)), active: id };
}

/** As `shown`, without bringing it to the front. */
export function readAgain(tabs: Tabs, item: OpenedItem, over = false): Tabs {
  return tabOf(tabs, item.id) === undefined ? tabs : { ...shown(tabs, item, over), active: tabs.active };
}

/** Once tab `id` was saved: `sent` is what it had then, and it may have more by now. */
export function saved(tabs: Tabs, id: number, { id: request, name, version, credentials }: OpenedItem, sent: EditedItem): Tabs {
  return withPlace(tabs, (tab) => (tab.id === id ? { kind: "saved", request, name, version, credentials, was: sent } : tab.place));
}

/** Once tab `id` was saved as a new request, which names its files, `files`, from another folder. */
export function savedAsNew(tabs: Tabs, id: number, { opened: item, files: now }: SavedNewItem, sent: EditedItem, files: readonly string[]): Tabs {
  const names = new Map(files.map((file, at) => [file, now[at] ?? file]));
  const nameOf = (file: string) => names.get(file) ?? file;
  const all = { ...tabs, tabs: tabs.tabs.map((tab) => (tab.id === id ? withFiles(tab, nameOf) : tab)) };
  return saved(all, id, item, { ...sent, body: withItemFiles(sent.body, nameOf) });
}

/** Every file that a tab names, for the types of body that it does not have now too. */
export function filesOfTab({ body, place }: Draft): readonly string[] {
  const files = [body.file, ...body.parts.map(({ file }) => file), ...(place.kind === "saved" ? filesOf(place.was.body) : [])];
  return [...new Set(files.filter((file) => file !== ""))];
}

/** A tab that calls each of its files what `nameOf` says. */
function withFiles(tab: Draft, nameOf: (file: string) => string): Draft {
  const { body, place } = tab;
  const parts = body.parts.map((part) => ({ ...part, file: nameOf(part.file) }));
  const was = place.kind === "saved" ? { ...place, was: { ...place.was, body: withItemFiles(place.was.body, nameOf) } } : place;
  return { ...tab, body: { ...body, file: nameOf(body.file), parts }, place: was };
}

function withItemFiles(body: EditedItem["body"], nameOf: (file: string) => string): EditedItem["body"] {
  switch (body.type) {
    case "file":
    case "textFile":
      return { ...body, file: nameOf(body.file) };
    case "graphql":
      return { ...body, file: body.file === null ? null : nameOf(body.file) };
    case "multipart":
      return { ...body, parts: body.parts.map((part) => ({ ...part, file: part.file === null ? null : nameOf(part.file) })) };
    case "none":
    case "text":
    case "form":
      return body;
    default: {
      const unknown: never = body;
      return unknown;
    }
  }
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

/** What a tab's files are named from; `null` when it is in no folder, where a name says it all. */
function namedFrom(place: Place): TreeItemItem | null {
  if (place.kind === "saved") return { kind: "request", id: place.request };
  return place.folder === null ? null : { kind: "folder", id: place.folder };
}

/** The files that the tabs name: the core is asked what they are called once something moves. */
export function namedFiles(tabs: Tabs): NamedFileItem[] {
  return tabs.tabs.flatMap((tab) => {
    const from = namedFrom(tab.place);
    return from === null ? [] : filesOfTab(tab).map((file) => ({ from, file }));
  });
}

/** Once `item` has another id, `to`, and the tabs' files `named` are called `files`. */
export function relocated(tabs: Tabs, item: TreeItemItem, { id: to, files }: RelocatedItem, named: readonly NamedFileItem[]): Tabs {
  const keyOfFile = (from: TreeItemItem, file: string) => `${keyOf(from)}\u0000${file}`;
  const names = new Map(named.map(({ from, file }, at) => [keyOfFile(from, file), files[at] ?? file]));
  const all = tabs.tabs.map((tab) => {
    const from = namedFrom(tab.place);
    return from === null ? tab : withFiles(tab, (file) => names.get(keyOfFile(from, file)) ?? file);
  });
  return withPlace({ ...tabs, tabs: all }, ({ place }) => {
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

const BLANK_ROW: Omit<Row, "id"> = { name: "", value: "", enabled: true, description: null };
export const BLANK_PART: Omit<PartRow, "id"> = { ...BLANK_ROW, isFile: false, file: "", contentType: "" };

/** With a row changed; one that is not there is a new one at the end. */
function withRow<T extends Row>(rows: readonly T[], blank: Omit<T, "id">, id: number, change: Partial<Omit<T, "id">>): readonly T[] {
  if (rows.some((row) => row.id === id)) return rows.map((row) => (row.id === id ? { ...row, ...change } : row));
  return [...rows, { ...blank, id, ...change } as T];
}

const without = <T extends Row>(rows: readonly T[], id: number) => rows.filter((row) => row.id !== id);
const rowAfter = (now: Written, id: number) => Math.max(now.nextRow, id + 1);

/** With a header changed; `id` can be `nextRow`, for a new one at the end. As the ones below. */
export function withHeader(now: Written, id: number, change: Partial<Omit<Row, "id">>): Partial<Written> {
  return { headers: withRow(now.headers, BLANK_ROW, id, change), nextRow: rowAfter(now, id) };
}

export function withoutHeader(now: Written, id: number): Partial<Written> {
  return { headers: without(now.headers, id) };
}

/** With a field of the form changed. */
export function withField(now: Written, id: number, change: Partial<Omit<Row, "id">>): Partial<Written> {
  return { body: { ...now.body, fields: withRow(now.body.fields, BLANK_ROW, id, change) }, nextRow: rowAfter(now, id) };
}

export function withoutField(now: Written, id: number): Partial<Written> {
  return { body: { ...now.body, fields: without(now.body.fields, id) } };
}

export function withPart(now: Written, id: number, change: Partial<Omit<PartRow, "id">>): Partial<Written> {
  return { body: { ...now.body, parts: withRow(now.body.parts, BLANK_PART, id, change) }, nextRow: rowAfter(now, id) };
}

export function withoutPart(now: Written, id: number): Partial<Written> {
  return { body: { ...now.body, parts: without(now.body.parts, id) } };
}

/** Whether a row has something written. */
export function isWritten(row: Row): boolean {
  return row.name !== "" || row.value !== "";
}

function isWrittenPart(part: PartRow): boolean {
  return part.name !== "" || part.isFile || part.value !== "" || part.contentType !== "";
}

/** Whether a body goes with the request. */
export function hasBody({ kind, text, query, queryVariables, operation, fromFile, file, fields, parts }: DraftBody): boolean {
  switch (kind) {
    case "none":
      return false;
    case "json":
    case "xml":
    case "text":
      return fromFile ? file !== "" : text !== "";
    case "graphql":
      return (fromFile ? file : query) + queryVariables + operation !== "";
    case "form":
      return fields.some((row) => row.enabled && isWritten(row));
    case "multipart":
      return parts.some((part) => part.enabled && isWrittenPart(part));
    case "file":
      return file !== "";
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** The values of the names in the address: those of names that are not there any more stay in
 *  the tab. */
function pathItem({ address, path }: Written): Record<string, string> {
  return Object.fromEntries(pathNames(address).map((name) => [name, path[name] ?? ""]));
}

const rowItem = ({ name, value, enabled, description }: Row): RowItem => ({ name, value, enabled, description });
const partItem = (part: PartRow) => ({
  ...rowItem(part),
  value: part.isFile ? null : part.value,
  file: part.isFile ? part.file : null,
  contentType: part.contentType === "" ? null : part.contentType,
});

function bodyItem({ kind, text, query, queryVariables, operation, variables, fromFile, file, fields, parts }: DraftBody): EditedItem["body"] {
  switch (kind) {
    case "none":
      return { type: "none" };
    case "json":
    case "xml":
    case "text":
      return fromFile ? { type: "textFile", kind, file } : { type: "text", kind, text, variables };
    case "graphql":
      return { type: "graphql", query: fromFile ? "" : query, file: fromFile ? file : null, queryVariables, operation, variables };
    case "form":
      return { type: "form", fields: fields.filter(isWritten).map(rowItem) };
    case "multipart":
      return { type: "multipart", parts: parts.filter(isWrittenPart).map(partItem) };
    case "file":
      return { type: "file", file };
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

function authItem({ kind, username, password, token, keyName, keyValue, place, accessKey, secretKey, sessionToken, region, service }: DraftAuth): AuthItem | null {
  switch (kind) {
    case "inherit":
      return null;
    case "none":
      return { type: "none" };
    case "basic":
      return { type: "basic", username, password };
    case "bearer":
      return { type: "bearer", token };
    case "apiKey":
      return { type: "apiKey", name: keyName, value: keyValue, place };
    case "aws":
      return { type: "aws", accessKey, secretKey, sessionToken: sessionToken === "" ? null : sessionToken, region, service };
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

/** What the core is asked to send, and in which environment. */
export function draftItem(draft: Draft, environment: string | null = null): DraftItem {
  const { method, address, headers, auth, body, redirects, times, place } = draft;
  return {
    method,
    address,
    path: pathItem(draft),
    headers: headers.map(({ name, value, enabled }) => ({ name, value, enabled })),
    auth: authItem(auth),
    body: bodyItem(body),
    followRedirects: redirectsItem(redirects),
    times: timesItem(times),
    folder: folderOf(place),
    saved: place.kind === "saved" ? { id: place.request, version: place.version } : null,
    environment,
  };
}

/** What the core is asked to save. */
export function editedItem(written: Written): EditedItem {
  return {
    method: written.method,
    ...partsOf(written),
    path: pathItem(written),
    headers: written.headers.filter(isWritten).map(rowItem),
    auth: authItem(written.auth),
    body: bodyItem(written.body),
    followRedirects: redirectsItem(written.redirects),
    times: timesItem(written.times),
    description: written.description === "" ? null : written.description,
  };
}

function sameRows(some: readonly RowItem[], others: readonly RowItem[]): boolean {
  const same = (a: RowItem, b: RowItem | undefined) => a.name === b?.name && a.value === b.value && a.enabled === b.enabled && a.description === b.description;
  return some.length === others.length && some.every((row, at) => same(row, others[at]));
}

function isNoBody(body: EditedItem["body"]): boolean {
  switch (body.type) {
    case "none":
      return true;
    case "text":
      return body.text === "";
    case "textFile":
    case "file":
      return body.file === "";
    case "form":
      return body.fields.length === 0;
    case "multipart":
      return body.parts.length === 0;
    case "graphql":
      return (body.file ?? body.query) + body.queryVariables + body.operation === "";
    default: {
      const unknown: never = body;
      return unknown;
    }
  }
}

/** A body with nothing written is none. */
function sameBody(one: EditedItem["body"], other: EditedItem["body"]): boolean {
  if (isNoBody(one) || isNoBody(other)) return isNoBody(one) && isNoBody(other);
  // A text can be long: it is not written again to be compared.
  if (one.type === "text" && other.type === "text") return one.kind === other.kind && one.variables === other.variables && one.text === other.text;
  // Both were made by `bodyItem`, with their fields in the same order.
  return one.type === other.type && JSON.stringify(one) === JSON.stringify(other);
}

/** Whether a tab has something that no file has, nor the history. */
export function isChanged(tab: Draft): boolean {
  if (tab.past !== null && tab.place.kind === "new") return !sameRequest(tab, tab.past.was);
  if (tab.place.kind === "new") {
    const { text, query, queryVariables, operation, file, fields, parts } = tab.body;
    const { username, password, token, keyName, keyValue, accessKey, secretKey, sessionToken, region, service } = tab.auth;
    if ([username, password, token, keyName, keyValue, accessKey, secretKey, sessionToken, region, service].some((one) => one !== "")) return true;
    if (tab.times.connect !== "" || tab.times.whole !== "") return true;
    return tab.redirects !== "inherit" || tab.description !== "" || tab.address !== "" || text + query + queryVariables + operation + file !== "" || [...tab.query, ...tab.headers, ...fields].some(isWritten) || parts.some(isWrittenPart);
  }
  return !sameRequest(tab, tab.place.was);
}

function sameRequest(tab: Draft, was: EditedItem): boolean {
  const now = editedItem(tab);
  const names = Object.keys(now.path);
  return (
    now.method === was.method &&
    now.url === was.url &&
    now.followRedirects === was.followRedirects &&
    now.times.connect === was.times.connect &&
    now.times.whole === was.times.whole &&
    now.description === was.description &&
    names.length === Object.keys(was.path).length &&
    names.every((name) => now.path[name] === was.path[name]) &&
    sameRows(now.query, was.query) &&
    sameRows(now.headers, was.headers) &&
    // Both as `authItem` makes them, with their fields in the same order.
    JSON.stringify(now.auth) === JSON.stringify(authItem(writtenAuth(was.auth))) &&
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

/** Tab `id` moved to position `to` (counted after it is taken out), or as near as it can go. */
export function moved(tabs: Tabs, id: number, to: number): Tabs {
  const tab = tabs.tabs.find((one) => one.id === id);
  if (tab === undefined) return tabs;
  const rest = tabs.tabs.filter((one) => one.id !== id);
  const at = placeFor(tabs, id, to);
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

/** The tabs that can be saved on their own: those of a request whose file is as they read it, with
 *  something else written. */
export function waitingToSave(tabs: Tabs, changed: readonly ChangedItem[]): readonly Draft[] {
  return tabs.tabs.filter((tab) => tab.place.kind === "saved" && isChanged(tab) && changeOf(tab, changed) === null);
}
