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
  /** Its folders, then its requests. */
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
  readonly selected: TreeItemItem | null;
  /** The ids of the folders that are open. */
  readonly open: ReadonlySet<string>;
  readonly filter: string;
};

export const NO_VIEW: TreeView = { selected: null, open: new Set(), filter: "" };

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

/** Whether the folder `id` is a collection: the person's own, or right inside a team's folder. */
export function isCollection(id: string): boolean {
  const parent = parentOf(id);
  return !isTeam(id) && (parent === null || isTeam(parent));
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
  const above = (id: string) => {
    const parent = parentOf(id);
    return parent === null ? undefined : folders.get(parent);
  };
  for (const { id, name, team, problem } of state.folders) {
    const parent = above(id);
    const folder: Building = { kind: "folder", id, name, team, problem, inside: [], text: `${parent?.text ?? ""} ${name.toLowerCase()}` };
    folders.set(id, folder);
    nodes.set(keyOf(folder), folder);
    (parent?.inside ?? collections).push(folder);
  }
  for (const { id, name, says } of state.requests) {
    const parent = above(id);
    const { method, url } = says.kind === "loaded" ? says : { method: "", url: "" };
    const text = `${parent?.text ?? ""} ${name} ${method} ${url}`.toLowerCase();
    const request: Request = { kind: "request", id, name, problem: says.kind === "broken" ? says.problem : null, method, url, text };
    nodes.set(keyOf(request), request);
    parent?.inside.push(request);
  }
  return { collections, folders: [...folders.values()], nodes, count: state.requests.length, problems: state.problems, changed: state.changed };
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

/** With `item` selected and in sight: every folder above it open, and no filter that hides it. */
export function revealed(view: TreeView, item: TreeItemItem): TreeView {
  const open = new Set(view.open);
  for (let above = parentOf(item.id); above !== null; above = parentOf(above)) open.add(above);
  return { selected: item, open, filter: "" };
}

/** Once `item` has another id, `to`. */
export function viewAfter(view: TreeView, item: TreeItemItem, to: string): TreeView {
  const { selected } = view;
  return {
    ...view,
    selected: selected && { ...selected, id: idAfter(item, selected.kind, selected.id, to) },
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

/** Whether `item` can go in the folder `inside`; `null` is out of them all, where only a folder
 *  can be. Nothing leaves a team's folder, nor comes into it. */
export function canGoIn(item: TreeItemItem, inside: string | null): boolean {
  if (inside === parentOf(item.id) || isTeam(item.id) || teamOf(inside ?? "") !== teamOf(item.id)) return false;
  if (item.kind === "request") return inside !== null && !isTeam(inside);
  return inside === null || (inside !== item.id && !inside.startsWith(`${item.id}/`));
}

/** The rows to draw of `count`, `rowH` tall each: those in sight and `more` at each side. */
export function inSight(top: number, height: number, rowH: number, count: number, more = 8): { readonly from: number; readonly to: number } {
  if (rowH <= 0) return { from: 0, to: 0 };
  const from = Math.max(0, Math.min(Math.floor(top / rowH) - more, count));
  return { from, to: Math.max(from, Math.min(Math.ceil((top + height) / rowH) + more, count)) };
}
