// The tree of saved requests: what needs no window. Filtering 2,000 requests must answer within
// one frame, so each one's text is made lower case once, when the tree is built, and a filter
// only compares strings. After SpelaionSSH's (`95814ab`).
import type { ChangedItem_Serialize as ChangedItem, FileProblemItem_Serialize as FileProblemItem, TreeItemItem, TreeState_Serialize as TreeState } from "./bindings";

export type Folder = {
  readonly kind: "folder";
  /** `shop/orders`. In a team's folder, after that folder's own: `/ab12/shop/orders`. */
  readonly id: string;
  readonly name: string;
  /** Where it is, when it is a whole folder of a team, with its collections in it. */
  readonly team: string | null;
  readonly problem: FileProblemItem | null;
  /** Whether somebody chose the order of what is in it. */
  readonly ordered: boolean;
  /** Its folders and its requests, in their order. */
  readonly inside: readonly Node[];
  /** What a filter looks in: its name and those of the folders above it, lower case. */
  readonly text: string;
};

export type Request = {
  readonly kind: "request";
  readonly id: string;
  readonly name: string;
  /** Its file does not load: `method` and `url` are empty then. */
  readonly problem: FileProblemItem | null;
  readonly method: string;
  readonly url: string;
  readonly text: string;
};

export type Node = Folder | Request;

export type Tree = {
  readonly collections: readonly Folder[];
  /** Whether somebody chose the order of the person's collections. */
  readonly ordered: boolean;
  /** Every folder, each before those inside it. */
  readonly folders: readonly Folder[];
  readonly nodes: ReadonlyMap<string, Node>;
  /** How many requests there are. */
  readonly count: number;
  /** What is of no request and of no folder. */
  readonly problems: readonly FileProblemItem[];
  readonly changed: readonly ChangedItem[];
};

/** How the page shows the tree. */
export type TreeView = {
  /** Where the keys are, and what is opened. */
  readonly selected: TreeItemItem | null;
  /** Whether that one is not chosen: a folder that Shift goes through and does not take whole. */
  readonly passing: boolean;
  /** The others that are chosen with it. */
  readonly also: readonly TreeItemItem[];
  /** The one that Shift chooses from. */
  readonly from: TreeItemItem | null;
  /** The ids of the folders that are open. */
  readonly open: ReadonlySet<string>;
  readonly filter: string;
};

export const NO_VIEW: TreeView = { selected: null, passing: false, also: [], from: null, open: new Set(), filter: "" };

/** One name for an item: a request and a folder may have the same id. */
export function keyOf({ kind, id }: TreeItemItem): string {
  return `${kind}:${id}`;
}

export function sameItem(one: TreeItemItem | null, other: TreeItemItem | null): boolean {
  return one?.kind === other?.kind && one?.id === other?.id;
}

/** The folder that `id` is in; `null` for a collection of the person's, and for a whole folder of
 *  a team, whose id is `/` and its key. */
export function parentOf(id: string): string | null {
  const slash = id.lastIndexOf("/");
  return slash <= 0 ? null : id.slice(0, slash);
}

/** The id of the team's folder that `id` is in, or is; `null` for what is the person's own. */
export function teamOf(id: string): string | null {
  return id.startsWith("/") ? `/${id.split("/")[1] ?? ""}` : null;
}

/** Whether the folder `id` is a whole one of a team: it has only collections, and what is done
 *  with a folder of the tree is not done with it. */
export function isTeam(id: string): boolean {
  return teamOf(id) === id;
}

/** What the id `one`, of a request or a folder, is once `item` is `to`. */
export function idAfter(item: TreeItemItem, kind: TreeItemItem["kind"], one: string, to: string): string {
  if (item.kind === kind && one === item.id) return to;
  return item.kind === "folder" && one.startsWith(`${item.id}/`) ? to + one.slice(item.id.length) : one;
}

export function buildTree(state: TreeState): Tree {
  type Building = Omit<Folder, "inside"> & { readonly inside: Node[] };
  const folders = new Map<string, Building>();
  const collections: Building[] = [];
  const nodes = new Map<string, Node>();
  const places = new Map<Node, number>();
  const above = (id: string) => {
    const parent = parentOf(id);
    return parent === null ? undefined : folders.get(parent);
  };
  for (const { id, name, at, ordered, team, problem } of state.folders) {
    const parent = above(id);
    const folder: Building = { kind: "folder", id, name, team, problem, ordered, inside: [], text: `${parent?.text ?? ""} ${name.toLowerCase()}` };
    folders.set(id, folder);
    nodes.set(keyOf(folder), folder);
    places.set(folder, at);
    (parent?.inside ?? collections).push(folder);
  }
  for (const { id, name, at, says } of state.requests) {
    const parent = above(id);
    const { method, url } = says.kind === "loaded" ? says : { method: "", url: "" };
    const text = `${parent?.text ?? ""} ${name} ${method} ${url}`.toLowerCase();
    const request: Request = { kind: "request", id, name, problem: says.kind === "broken" ? says.problem : null, method, url, text };
    nodes.set(keyOf(request), request);
    places.set(request, at);
    parent?.inside.push(request);
  }
  const inOrder = (one: Node, other: Node) => (places.get(one) ?? 0) - (places.get(other) ?? 0);
  for (const { inside } of folders.values()) inside.sort(inOrder);
  collections.sort(inOrder);
  return { collections, ordered: state.ordered, folders: [...folders.values()], nodes, count: state.requests.length, problems: state.problems, changed: state.changed };
}

/** A row on screen, and its place among those in the same folder. */
export type Row = {
  readonly node: Node;
  readonly depth: number;
  /** Whether what is inside is shown; `null` for a request. */
  readonly open: boolean | null;
  readonly at: number;
  readonly of: number;
};

/** The words of a filter. Each one has to be somewhere in what is found. */
export function wordsOf(filter: string): readonly string[] {
  return filter.toLowerCase().split(/\s+/).filter((word) => word !== "");
}

/** The rows on screen. With no words, what is in a folder shows when it is open; with them, only
 *  what has them all, in the folders above it. */
export function rowsOf(tree: Tree, open: ReadonlySet<string>, words: readonly string[]): readonly Row[] {
  const rows: { node: Node; depth: number; open: boolean | null; at: number; of: number }[] = [];
  const filtering = words.length > 0;
  const has = (node: Node) => words.every((word) => node.text.includes(word));
  const walk = (nodes: readonly Node[], depth: number): number => {
    const mine = [];
    for (const node of nodes) {
      const row = { node, depth, open: node.kind === "request" ? null : filtering || open.has(node.id), at: 0, of: 0 };
      const start = rows.length;
      if (node.kind === "request") {
        if (filtering && !has(node)) continue;
        rows.push(row);
      } else {
        rows.push(row);
        const inside = row.open ? walk(node.inside, depth + 1) : 0;
        if (filtering && inside === 0 && !has(node)) {
          rows.length = start;
          continue;
        }
      }
      mine.push(row);
      row.at = mine.length;
    }
    for (const row of mine) row.of = mine.length;
    return mine.length;
  };
  walk(tree.collections, 0);
  return rows;
}

/** How many of the rows are requests. */
export function requestCount(rows: readonly Row[]): number {
  return rows.reduce((count, { node }) => (node.kind === "request" ? count + 1 : count), 0);
}

/** The row of the folder that the row `index` is in; -1 for a collection. */
export function parentIndex(rows: readonly Row[], index: number): number {
  const depth = rows[index]?.depth ?? 0;
  for (let at = index - 1; at >= 0; at -= 1) if ((rows[at]?.depth ?? 0) < depth) return at;
  return -1;
}

/** Where a key moves the selection in a list of `count` rows; `null` when it does not. `page` is
 *  how many are in sight. */
export function movedTo(key: string, index: number, count: number, page: number): number | null {
  if (count === 0) return null;
  const last = count - 1;
  switch (key) {
    case "ArrowDown":
      return Math.min(index + 1, last);
    case "ArrowUp":
      return index < 0 ? last : Math.max(index - 1, 0);
    case "PageDown":
      return Math.min(Math.max(index, 0) + page, last);
    case "PageUp":
      return Math.max(index - page, 0);
    case "Home":
      return 0;
    case "End":
      return last;
    default:
      return null;
  }
}

/** With `items` chosen and no other; the keys stay where they are when it is one of them. */
export function choosing(view: TreeView, items: readonly TreeItemItem[]): TreeView {
  const selected = items.find((one) => sameItem(one, view.selected)) ?? items[0] ?? null;
  return { ...view, selected, passing: false, also: items.filter((one) => one !== selected), from: selected };
}

/** With `items` chosen and in sight: every folder above them open, and no filter that hides them. */
export function revealedAll(view: TreeView, items: readonly TreeItemItem[]): TreeView {
  const open = new Set(view.open);
  for (const { id } of items) for (let above = parentOf(id); above !== null; above = parentOf(above)) open.add(above);
  return { ...choosing(view, items), open, filter: "" };
}

/** The same with one. */
export function revealed(view: TreeView, item: TreeItemItem): TreeView {
  return revealedAll(view, [item]);
}

/** What is chosen. A whole folder of a team is chosen only alone: nothing that is done with several
 *  is done with it. */
function allChosen({ selected, passing, also }: TreeView): readonly TreeItemItem[] {
  const all = selected === null || passing ? also : [selected, ...also];
  return also.length === 0 ? all : all.filter(({ id }) => !isTeam(id));
}

/** The keys of what is chosen. */
export function chosenKeys(view: TreeView): ReadonlySet<string> {
  return new Set(allChosen(view).map(keyOf));
}

/** What is done with what is chosen is done with these, in the order of the tree: what is in a
 *  folder that is chosen too goes with it. */
export function chosenIn(tree: Tree, view: TreeView): readonly TreeItemItem[] {
  const keys = chosenKeys(view);
  const found: TreeItemItem[] = [];
  const walk = (nodes: readonly Node[]) => {
    for (const node of nodes) {
      if (keys.has(keyOf(node)) && !isTeam(node.id)) found.push({ kind: node.kind, id: node.id });
      else if (node.kind === "folder") walk(node.inside);
    }
  };
  walk(tree.collections);
  return found;
}

/** How many requests `items` are, with all that is in the folders among them, seen or not. */
export function requestsIn(tree: Tree, items: readonly TreeItemItem[]): number {
  const count = (node: Node | undefined): number => {
    if (node === undefined) return 0;
    return node.kind === "request" ? 1 : node.inside.reduce((all, one) => all + count(one), 0);
  };
  return items.reduce((all, item) => all + count(tree.nodes.get(keyOf(item))), 0);
}

/** With `item` chosen too, or no longer when it was. */
export function withOther(view: TreeView, item: TreeItemItem): TreeView {
  if (isTeam(item.id)) return view;
  const keys = chosenKeys(view);
  const all = allChosen(view).filter(({ id }) => !isTeam(id));
  if (!keys.has(keyOf(item))) return { ...view, selected: item, passing: false, also: all, from: item };
  const rest = all.filter((one) => !sameItem(one, item));
  return rest.length === 0 ? view : choosing(view, rest);
}

/** With every row chosen from the one where that started to `item`, where the keys are then. What is
 *  done with a folder is done with all that it has, so one is taken only when nothing of it is left
 *  out: it is closed, or every row in it is taken too. None is with a filter, that may hide a part
 *  of it. With nothing to take, `item` is chosen alone. */
export function withAllTo(view: TreeView, rows: readonly Row[], item: TreeItemItem): TreeView {
  const at = (one: TreeItemItem | null) => rows.findIndex(({ node }) => sameItem(node, one));
  const to = at(item);
  const began = at(view.from) < 0 ? at(view.selected) : at(view.from);
  const from = began < 0 ? to : began;
  const filtering = wordsOf(view.filter).length > 0;
  const end = Math.max(from, to) + 1;
  // The row after those taken is in every folder that is not whole.
  const next = rows[end]?.node.id ?? "";
  const between = rows
    .slice(Math.min(from, to), end)
    .filter(({ node, open }) => node.kind === "request" || (!filtering && (open !== true || !next.startsWith(`${node.id}/`))))
    .map(({ node: { kind, id } }) => ({ kind, id }));
  const first = rows[from]?.node ?? item;
  const start = { kind: first.kind, id: first.id };
  if (between.every(({ id }) => isTeam(id))) return { ...choosing(view, [item]), from: start };
  return { ...view, selected: item, passing: !between.some((one) => sameItem(one, item)), also: between.filter((one) => !sameItem(one, item)), from: start };
}

/** With the folder `folder` closed. What is in it is no longer chosen, as it would not be seen: when
 *  nothing else is, the folder is. */
export function withClosed(view: TreeView, folder: string): TreeView {
  const open = new Set(view.open);
  open.delete(folder);
  const isIn = ({ id }: TreeItemItem) => id.startsWith(`${folder}/`);
  const all = allChosen(view);
  if (!all.some(isIn)) return { ...view, open };
  const rest = all.filter((one) => !isIn(one));
  if (rest.length === 0) return { ...choosing(view, [{ kind: "folder", id: folder }]), open };
  const { selected, from } = view;
  if (selected === null || isIn(selected)) return { ...choosing(view, rest), open };
  return { ...view, also: view.also.filter((one) => !isIn(one)), from: from !== null && isIn(from) ? selected : from, open };
}

/** Once `item` has another id, `to`. */
export function viewAfter(view: TreeView, item: TreeItemItem, to: string): TreeView {
  const after = (one: TreeItemItem): TreeItemItem => ({ ...one, id: idAfter(item, one.kind, one.id, to) });
  return {
    ...view,
    selected: view.selected && after(view.selected),
    also: view.also.map(after),
    from: view.from && after(view.from),
    open: new Set([...view.open].map((id) => idAfter(item, "folder", id, to))),
  };
}

/** The folder where what is made goes: the one selected, or the one that the request selected is
 *  in. */
export function folderSelected({ selected }: TreeView): string | null {
  if (selected === null) return null;
  return selected.kind === "folder" ? selected.id : parentOf(selected.id);
}

/** The names of the folders down to `id`, the outermost first. */
export function namesTo(tree: Tree, id: string): readonly string[] {
  const names: string[] = [];
  for (let at: string | null = id; at !== null; at = parentOf(at)) names.unshift(tree.nodes.get(keyOf({ kind: "folder", id: at }))?.name ?? at);
  return names;
}

/** Whether `items` can go in the folder `inside`, where they are not all yet; `null` is out of them
 *  all, where only a folder can be. Nothing leaves a team's folder, nor comes into it. */
export function canGoIn(items: readonly TreeItemItem[], inside: string | null): boolean {
  return items.some(({ id }) => inside !== parentOf(id)) && items.every((item) => canBeIn(item, inside));
}

/** The same, where the one that it is in counts too. */
function canBeIn(item: TreeItemItem, inside: string | null): boolean {
  if (isTeam(item.id) || teamOf(inside ?? "") !== teamOf(item.id)) return false;
  if (item.kind === "request") return inside !== null && !isTeam(inside);
  return inside === null || (inside !== item.id && !inside.startsWith(`${item.id}/`));
}

/** A place among what is in the folder `inside`: before `before`, or with `null` the last one. */
export type Spot = { readonly inside: string | null; readonly before: TreeItemItem | null };

/** What has a place in the folder `inside`. A whole folder of a team is no collection of the
 *  person's. */
function placesIn(tree: Tree, inside: string | null): readonly Node[] {
  const folder = inside === null ? undefined : tree.nodes.get(keyOf({ kind: "folder", id: inside }));
  return folder?.kind === "folder" ? folder.inside : tree.collections.filter(({ id }) => !isTeam(id));
}

/** The place at `at` of what is in `inside`, counted without `items`, which are together there in
 *  their order; `null` when they cannot go there, or are there. */
function spotAt(tree: Tree, items: readonly TreeItemItem[], inside: string | null, at: (others: readonly Node[]) => number): Spot | null {
  if (items.length === 0 || !items.every((item) => canBeIn(item, inside))) return null;
  const all = placesIn(tree, inside);
  const own = new Set(items.map(keyOf));
  const others = all.filter((one) => !own.has(keyOf(one)));
  const place = at(others);
  if (place < 0 || place > others.length) return null;
  const then = [...others.slice(0, place), ...items, ...others.slice(place)];
  if (then.length === all.length && all.every((one, n) => sameItem(one, then[n] ?? null))) return null;
  const before = others[place];
  return { inside, before: before === undefined ? null : { kind: before.kind, id: before.id } };
}

/** The place just before `other`, or just `after` it. */
export function spotBeside(tree: Tree, items: readonly TreeItemItem[], other: TreeItemItem, after: boolean): Spot | null {
  if (isTeam(other.id) || items.some((item) => sameItem(item, other))) return null;
  return spotAt(tree, items, parentOf(other.id), (others) => others.findIndex((one) => sameItem(one, other)) + (after ? 1 : 0));
}

/** The place one up (`-1`) from the first of `items`, or one down (`1`) from the last one; `null`
 *  when they are not all in the same folder. */
export function spotNext(tree: Tree, items: readonly TreeItemItem[], by: -1 | 1): Spot | null {
  const inside = parentOf(items[0]?.id ?? "");
  const all = placesIn(tree, inside);
  const own = new Set(items.map(keyOf));
  const at = all.flatMap((one, n) => (own.has(keyOf(one)) ? [n] : []));
  const [first, last] = [at[0], at.at(-1)];
  if (first === undefined || last === undefined || at.length !== items.length) return null;
  return spotAt(tree, items, inside, () => (by < 0 ? first - 1 : last - items.length + 2));
}

/** Whether somebody chose the order of what is in `inside`; with `null`, of the person's
 *  collections. */
export function isOrdered(tree: Tree, inside: string | null): boolean {
  if (inside === null) return tree.ordered;
  const folder = tree.nodes.get(keyOf({ kind: "folder", id: inside }));
  return folder?.kind === "folder" && folder.ordered;
}

/** The rows to draw of `count`, `rowH` tall each: those in sight and `more` at each side. */
export function inSight(top: number, height: number, rowH: number, count: number, more = 8): { readonly from: number; readonly to: number } {
  if (rowH <= 0) return { from: 0, to: 0 };
  const from = Math.max(0, Math.min(Math.floor(top / rowH) - more, count));
  return { from, to: Math.max(from, Math.min(Math.ceil((top + height) / rowH) + more, count)) };
}
