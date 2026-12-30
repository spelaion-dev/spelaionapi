import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, type NamedFileItem, type RelocatedItem_Serialize as RelocatedItem, type TreeItemItem, type WhereItem } from "./bindings";
import { activated, closed, editedItem, filesOfTab, folderOf, isChanged, named, namedFiles, type Place, readAgain, relocated, saved, savedAsNew, shown, shownItems, tabOf } from "./drafts";
import { errorText } from "./errorText";
import { buildTree, idAfter, keyOf, NO_VIEW, parentOf, revealed, type Spot, teamOf, type Tree, type TreeView, viewAfter } from "./tree";
import { filesRead } from "./useInherited";
import type { TabsState } from "./useTabs";

/** Why a tab was not saved, in words. */
export type NotSaved = { readonly tab: number; readonly reason: string };

/** Whether a tab was saved. `"changed"`: its file is not what the tab read, and the person has
 *  to say whether to write over it. */
export type SaveOutcome = "saved" | "changed" | "failed";

/** The saved requests: their tree, as their files are, and what the person does with them. The
 *  files are read again after each change, and when the window comes back to the front: somebody
 *  may have changed them elsewhere. */
export function useRequests({ now, change }: TabsState) {
  const { t } = useTranslation("shell");
  const [tree, setTree] = useState<Tree | null>(null);
  const [view, setView] = useState<TreeView>(NO_VIEW);
  const [problem, setProblem] = useState<string | null>(null);
  const [notSaved, setNotSaved] = useState<NotSaved | null>(null);
  const words = useRef(t);
  words.current = t;
  const reading = useRef({ turn: 0, first: true });
  /** The requests on their way to a tab, and the tabs on their way to a file. */
  const busy = useRef({ opening: new Set<string>(), saving: new Set<number>() });

  const failed = (what: "read" | "open" | "duplicate" | "move" | "moveWhole" | "sort" | "delete" | "close", error: CommandError, name = "") =>
    setProblem(words.current(`tree.failed.${what}`, { name, detail: errorText(words.current, error) }));

  const refresh = useCallback(async () => {
    const turn = (reading.current.turn += 1);
    const result = await commands.listRequests(shownItems(now()));
    // One that was asked for later knows better.
    if (turn !== reading.current.turn) return;
    filesRead();
    if (result.status === "error") {
      failed("read", result.error);
      return;
    }
    const next = buildTree(result.data);
    if (reading.current.first) {
      reading.current.first = false;
      setView((view) => ({ ...view, open: new Set([...view.open, ...next.collections.map(({ id }) => id)]) }));
    }
    change((tabs) => named(tabs, (request) => next.nodes.get(keyOf({ kind: "request", id: request }))?.name));
    // A tab with nothing of its own follows its file.
    const read = new Set<string>();
    for (const { id, now: file } of next.changed) {
      const tab = tabOf(now(), id);
      if (file.kind !== "another" || tab === undefined || isChanged(tab)) continue;
      const again = await commands.openRequest(id);
      if (again.status === "error" || again.data === null) continue;
      const item = again.data;
      change((tabs) => readAgain(tabs, item));
      read.add(id);
    }
    if (turn === reading.current.turn) setTree({ ...next, changed: next.changed.filter(({ id }) => !read.has(id)) });
  }, [now, change]);

  useEffect(() => {
    const onFocus = () => void refresh();
    onFocus();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);

  const nameOf = (request: string) => tree?.nodes.get(keyOf({ kind: "request", id: request }))?.name ?? request;

  /** Shows a saved request in a tab, in front; says whether it could. */
  const open = async (request: string): Promise<boolean> => {
    setProblem(null);
    const { opening } = busy.current;
    const tab = tabOf(now(), request);
    if (tab !== undefined) {
      change((tabs) => activated(tabs, tab.id));
      return true;
    }
    if (opening.has(request)) return false;
    opening.add(request);
    const result = await commands.openRequest(request);
    opening.delete(request);
    if (result.status === "error") {
      failed("open", result.error, nameOf(request));
      return false;
    }
    const item = result.data;
    if (item === null) void refresh();
    else change((tabs) => shown(tabs, item));
    return item !== null;
  };

  /** Shows in its tab what the file of a request says, whatever the tab has. */
  const reload = async (request: string) => {
    const result = await commands.openRequest(request);
    if (result.status === "error") failed("open", result.error, nameOf(request));
    else if (result.data !== null) {
      const item = result.data;
      change((tabs) => readAgain(tabs, item, true));
    }
    await refresh();
  };

  /** Saves the tab `id` over the request it shows. */
  const save = async (id: number, over: boolean): Promise<SaveOutcome> => {
    const { saving } = busy.current;
    const tab = now().tabs.find((one) => one.id === id);
    if (tab === undefined || tab.place.kind === "new" || saving.has(id)) return "failed";
    const { request, version } = tab.place;
    const sent = editedItem(tab);
    saving.add(id);
    setNotSaved(null);
    const result = await commands.saveRequest({ id: request, version }, sent, over);
    saving.delete(id);
    if (result.status === "ok") {
      change((tabs) => saved(tabs, id, result.data, sent));
      void refresh();
      return "saved";
    }
    if (result.error.kind === "request" && result.error.problem.kind === "changed") {
      await refresh();
      return "changed";
    }
    setNotSaved({ tab: id, reason: errorText(words.current, result.error) });
    return "failed";
  };

  /** Saves the tab `id` over the request it shows when nobody asked for it: never over a file that
   *  changed, nor with what may be secret. */
  const saveOnItsOwn = async (id: number): Promise<void> => {
    const { saving } = busy.current;
    const tab = now().tabs.find((one) => one.id === id);
    if (tab === undefined || tab.place.kind === "new" || saving.has(id)) return;
    const { request, version } = tab.place;
    const sent = editedItem(tab);
    saving.add(id);
    const result = await commands.saveOnItsOwn({ id: request, version }, sent);
    saving.delete(id);
    if (result.status === "error") {
      if (result.error.kind === "request" && result.error.problem.kind === "changed") await refresh();
      else setNotSaved({ tab: id, reason: errorText(words.current, result.error) });
      return;
    }
    const outcome = result.data;
    if (outcome.kind === "mayBeSecret") {
      setNotSaved({ tab: id, reason: words.current("tabs.mayBeSecret", { names: outcome.names.join(", ") }) });
      return;
    }
    setNotSaved((now) => (now?.tab === id ? null : now));
    change((tabs) => saved(tabs, id, outcome.opened, sent));
    void refresh();
  };

  /** What a dialog asks for: why it could not be done, in words, or `null`. */
  const done = async (result: { readonly status: "ok"; readonly data: TreeItemItem } | { readonly status: "error"; readonly error: CommandError }) => {
    if (result.status === "error") return errorText(words.current, result.error);
    setView((view) => revealed(view, result.data));
    await refresh();
    return null;
  };

  /** Saves the tab `id` as a new request. */
  const saveNew = async (id: number, place: WhereItem, name: string): Promise<string | null> => {
    const tab = now().tabs.find((one) => one.id === id);
    if (tab === undefined) return null;
    const sent = editedItem(tab);
    const files = [...filesOfTab(tab)];
    const result = await commands.saveNewRequest(place, name, sent, folderOf(tab.place), files);
    if (result.status === "error") return done(result);
    change((tabs) => savedAsNew(tabs, id, result.data, sent, files));
    setNotSaved(null);
    return done({ status: "ok", data: { kind: "request", id: result.data.opened.id } });
  };

  const createFolder = async (inside: string | null, name: string): Promise<string | null> => {
    const result = await commands.createFolder(inside, name);
    return done(result.status === "error" ? result : { status: "ok", data: { kind: "folder", id: result.data } });
  };

  /** Shows the collections that were just made. */
  const showNew = async (collections: readonly string[]) => {
    const [first] = collections;
    if (first !== undefined) setView((view) => ({ ...revealed(view, { kind: "folder", id: first }), open: new Set([...view.open, ...collections]) }));
    await refresh();
  };

  /** Goes on with what has another place or name, and says in the panel what was not saved then. */
  const follow = (item: TreeItemItem, name: string, now: RelocatedItem, files: readonly NamedFileItem[]) => {
    change((tabs) => relocated(tabs, item, now, files));
    setView((view) => viewAfter(view, item, now.id));
    if (now.problem !== null) failed("moveWhole", now.problem, name);
  };

  const rename = async (item: TreeItemItem, name: string): Promise<string | null> => {
    const files = namedFiles(now());
    const result = await commands.renameItem(item, name, files);
    if (result.status === "error") return done(result);
    follow(item, name, result.data, files);
    return done({ status: "ok", data: { ...item, id: result.data.id } });
  };

  const move = async (item: TreeItemItem, name: string, inside: string | null): Promise<string | null> => {
    const files = namedFiles(now());
    const result = await commands.moveItem(item, inside, files);
    if (result.status === "error") return done(result);
    follow(item, name, result.data, files);
    return done({ status: "ok", data: { ...item, id: result.data.id } });
  };

  /** Puts it in a place among those of a folder, and says in the panel why it could not. */
  const place = async (item: TreeItemItem, name: string, { inside, before }: Spot) => {
    setProblem(null);
    const files = namedFiles(now());
    const result = await commands.placeItem(item, inside, before, files);
    if (result.status === "ok") {
      follow(item, name, result.data, files);
      setView((view) => revealed(view, { ...item, id: result.data.id }));
    } else failed("move", result.error, name);
    await refresh();
  };

  /** What is in the folder `inside` is in alphabetical order again; with `null`, the collections. */
  const sort = async (inside: string | null) => {
    setProblem(null);
    const result = await commands.sortFolder(inside);
    if (result.status === "error") failed("sort", result.error);
    await refresh();
  };

  const duplicate = async (item: TreeItemItem, name: string) => {
    setProblem(null);
    const result = await commands.duplicateItem(item, words.current("tree.copyName", { name }));
    if (result.status === "error") failed("duplicate", result.error, name);
    else await done({ status: "ok", data: { ...item, id: result.data } });
  };

  /** Deletes it, and closes its tabs that have nothing else. */
  const remove = async (item: TreeItemItem, name: string) => {
    setProblem(null);
    const result = await commands.deleteItem(item);
    if (result.status === "error") failed("delete", result.error, name);
    else {
      const gone = "\u0000";
      const isOf = (request: string) => idAfter(item, "request", request, gone).startsWith(gone);
      change((tabs) => closed(tabs, tabs.tabs.filter((tab) => tab.place.kind === "saved" && isOf(tab.place.request) && !isChanged(tab)).map(({ id }) => id)));
      const parent = parentOf(item.id);
      setView((view) => ({ ...view, selected: parent === null ? null : { kind: "folder", id: parent } }));
    }
    await refresh();
  };

  /** Shows the team's folder `id`, open. */
  const showFolder = async (id: string) => {
    setView((view) => {
      const next = revealed(view, { kind: "folder", id });
      return { ...next, open: new Set([...next.open, id]) };
    });
    await refresh();
  };

  /** Closes a team's folder, and its tabs that have nothing else. Says whether it could. */
  const closeFolder = async (id: string, name: string): Promise<boolean> => {
    setProblem(null);
    const result = await commands.closeFolder(id);
    if (result.status === "error") failed("close", result.error, name);
    else {
      const isOf = ({ place }: { readonly place: Place }) => place.kind === "saved" && teamOf(place.request) === id;
      change((tabs) => closed(tabs, tabs.tabs.filter((tab) => isOf(tab) && !isChanged(tab)).map((tab) => tab.id)));
      setView((view) => ({ ...view, selected: null }));
    }
    await refresh();
    return result.status === "ok";
  };

  /** Moves it where it was left, and says in the panel why it could not. */
  const drop = async (item: TreeItemItem, name: string, inside: string | null) => {
    setProblem(null);
    const detail = await move(item, name, inside);
    if (detail !== null) setProblem(words.current("tree.failed.move", { name, detail }));
  };

  return { tree, view, setView, problem, notSaved, open, reload, save, saveOnItsOwn, saveNew, showNew, createFolder, rename, move, drop, place, sort, duplicate, remove, showFolder, closeFolder };
}
