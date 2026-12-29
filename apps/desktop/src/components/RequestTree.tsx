import { type KeyboardEvent, type Ref, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TreeItemItem } from "../bindings";
import { canGoIn, inSight, isTeam, keyOf, movedTo, parentIndex, type Row, sameItem, type Spot, spotBeside, spotNext, type Tree } from "../tree";
import { Icon } from "./Icons";

/** How far the pointer moves before a press on a row becomes a drag, in CSS pixels. */
const DRAG_DISTANCE = 4;

/** What a person does with a request or a folder of the tree. */
export type TreeActions = {
  /** Shows it in a tab, which takes the focus when `focus`. */
  readonly open: (request: string, focus: boolean) => void;
  readonly newRequest: (folder: string) => void;
  /** Asks for its name; `null` for a collection. */
  readonly newFolder: (inside: string | null) => void;
  readonly rename: (item: TreeItemItem) => void;
  readonly duplicate: (item: TreeItemItem) => void;
  /** Asks where. */
  readonly move: (item: TreeItemItem) => void;
  readonly moveTo: (item: TreeItemItem, inside: string | null) => void;
  /** Puts it in a place of the order that the team chooses. */
  readonly place: (item: TreeItemItem, spot: Spot) => void;
  /** Asks, and puts back in alphabetical order what is in a folder; with `null`, the collections. */
  readonly sort: (inside: string | null) => void;
  readonly remove: (item: TreeItemItem) => void;
  /** Shows all its requests as a script for k6. */
  readonly copyK6: (folder: string) => void;
  readonly openFolder: () => void;
  /** Shows what is not as it was trusted in a team's folder. */
  readonly review: (team: string) => void;
  readonly stopTrusting: (team: string) => void;
  readonly closeFolder: (team: string) => void;
  readonly newEnvironment: (team: string) => void;
};

/** Where what is dragged goes: in a folder, or beside a row. */
type Target =
  | { readonly kind: "in"; readonly inside: string | null }
  | { readonly kind: "beside"; readonly row: string; readonly after: boolean; readonly spot: Spot };

type Drag = {
  readonly item: TreeItemItem;
  readonly x: number;
  readonly y: number;
  readonly moving: boolean;
  /** Where it would go now, if it can be left there. */
  readonly target: Target | null;
};

/** The part of a folder's row, at each end, that is beside it and not in it. */
const EDGE = 0.25;

/** Where `item` goes when it is left at `y` of `row`: 0 is its top and 1 its bottom. */
function targetOn(tree: Tree, item: TreeItemItem, row: Row, y: number): Target | null {
  const { node } = row;
  const isFolder = node.kind === "folder";
  const edge = isFolder ? EDGE : 0.5;
  // Under an open folder is what is in it.
  const after = y >= 1 - edge && row.open !== true;
  if (after || y < edge) {
    const spot = spotBeside(tree, item, node, after);
    if (spot !== null) return { kind: "beside", row: keyOf(node), after, spot };
  }
  return isFolder && canGoIn(item, node.id) ? { kind: "in", inside: node.id } : null;
}

const sameTarget = (one: Target | null, other: Target | null) => JSON.stringify(one) === JSON.stringify(other);

const itemOf = ({ node: { kind, id } }: Row): TreeItemItem => ({ kind, id });
const elementId = (item: TreeItemItem) => `tree-${keyOf(item)}`;

/** The rows of the tree of requests: one tab stop, where the arrows move the selection. A click
 *  opens a folder or a request, Enter and a double click also take the focus to it, F2 gives it
 *  another name and Delete deletes it; dragging it to a folder moves it, and between two
 *  rows gives it that place, as Alt and the arrows do. Only the rows in sight are in the page. */
export function RequestTree({
  tree,
  rows,
  selected,
  filtering,
  actions,
  onSelect,
  onToggle,
  onMenu,
  handle,
}: {
  tree: Tree;
  rows: readonly Row[];
  selected: TreeItemItem | null;
  /** Every folder is open then, and none can be closed. */
  filtering: boolean;
  actions: TreeActions;
  onSelect: (item: TreeItemItem) => void;
  onToggle: (folder: string, open: boolean) => void;
  /** The menu of a row; with `null`, of the tree itself. */
  onMenu: (row: Row | null, x: number, y: number) => void;
  handle: Ref<HTMLUListElement>;
}) {
  const { t } = useTranslation("shell");
  const list = useRef<HTMLUListElement>(null);
  useImperativeHandle(handle, () => list.current as HTMLUListElement);
  const [sight, setSight] = useState({ top: 0, height: 0, rowH: 0 });
  const [drag, setDrag] = useState<Drag | null>(null);

  useLayoutEffect(() => {
    const element = list.current;
    if (element === null) return;
    const measure = () =>
      setSight({ top: element.scrollTop, height: element.clientHeight, rowH: Number.parseFloat(getComputedStyle(element).getPropertyValue("--row-h")) });
    measure();
    const watching = new ResizeObserver(measure);
    watching.observe(element);
    return () => watching.disconnect();
  }, []);

  const index = rows.findIndex((row) => sameItem(itemOf(row), selected));
  const current = rows[index];
  const { rowH } = sight;
  // What is selected comes into sight when it changes, and when a filter leaves it elsewhere.
  useLayoutEffect(() => {
    const element = list.current;
    if (element === null || index < 0 || rowH === 0) return;
    const top = index * rowH;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (top + rowH > element.scrollTop + element.clientHeight) element.scrollTop = top + rowH - element.clientHeight;
  }, [index, rowH]);

  // Dragging a row to a folder moves it there, and to the edge of another beside it; the space under the rows is out of them all.
  useEffect(() => {
    if (drag === null) return;
    const onMovePointer = (event: PointerEvent) => {
      const moving = drag.moving || Math.hypot(event.clientX - drag.x, event.clientY - drag.y) > DRAG_DISTANCE;
      const under = moving ? document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-row], .request-tree") : null;
      const row = rows[Number(under?.dataset.row ?? -1)];
      let target: Target | null = null;
      if (under && row !== undefined) {
        const box = under.getBoundingClientRect();
        target = targetOn(tree, drag.item, row, (event.clientY - box.top) / box.height);
      } else if (under && canGoIn(drag.item, null)) target = { kind: "in", inside: null };
      if (moving !== drag.moving || !sameTarget(target, drag.target)) setDrag({ ...drag, moving, target });
    };
    const onUp = () => {
      const { target } = drag;
      if (drag.moving && target?.kind === "in") actions.moveTo(drag.item, target.inside);
      else if (drag.moving && target?.kind === "beside") actions.place(drag.item, target.spot);
      setDrag(null);
    };
    const stop = () => setDrag(null);
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") stop();
    };
    window.addEventListener("pointermove", onMovePointer);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", stop);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMovePointer);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", stop);
      window.removeEventListener("keydown", onKey);
    };
  });

  const press = (row: Row, focus: boolean) => {
    if (row.node.kind === "request") actions.open(row.node.id, focus);
    else if (!filtering) onToggle(row.node.id, row.open !== true);
  };

  const onKey = (event: KeyboardEvent) => {
    const { key } = event;
    if (event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey && (key === "ArrowUp" || key === "ArrowDown")) {
      event.preventDefault();
      const spot = current === undefined || current.node.problem !== null ? null : spotNext(tree, itemOf(current), key === "ArrowUp" ? -1 : 1);
      // One that is held down would ask again before the first one is done.
      if (current !== undefined && spot !== null && !event.repeat) actions.place(itemOf(current), spot);
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const page = rowH === 0 ? 1 : Math.max(1, Math.floor(sight.height / rowH) - 1);
    const to = rows[movedTo(key, index, rows.length, page) ?? -1];
    if (to !== undefined) {
      event.preventDefault();
      onSelect(itemOf(to));
      return;
    }
    if (current === undefined) return;
    const item = itemOf(current);
    const isOpen = current.open === true;
    switch (key) {
      case "ArrowRight": {
        event.preventDefault();
        const next = rows[index + 1];
        if (current.open === false) onToggle(item.id, true);
        else if (isOpen && next !== undefined && next.depth > current.depth) onSelect(itemOf(next));
        return;
      }
      case "ArrowLeft": {
        event.preventDefault();
        const above = rows[parentIndex(rows, index)];
        if (isOpen && !filtering) onToggle(item.id, false);
        else if (above !== undefined) onSelect(itemOf(above));
        return;
      }
      case "Enter":
      case " ":
        event.preventDefault();
        // A key that is held down asks once.
        if (!event.repeat) press(current, true);
        return;
      case "F2":
        event.preventDefault();
        if (!isTeam(item.id)) actions.rename(item);
        return;
      case "Delete":
        event.preventDefault();
        if (!isTeam(item.id)) actions.remove(item);
        return;
      case "ContextMenu":
      case "F10": {
        if (key === "F10" && !event.shiftKey) return;
        event.preventDefault();
        const box = document.getElementById(elementId(item))?.getBoundingClientRect();
        onMenu(current, box ? box.left + box.width / 2 : 0, box?.bottom ?? 0);
        return;
      }
    }
  };

  const { from, to } = inSight(sight.top, sight.height, rowH, rows.length);
  const drawn = rows.slice(from, to);
  const gap = (count: number) => <li role="none" className="tree-gap" ref={(element) => element?.style.setProperty("--gap", `${count * rowH}px`)} />;
  return (
    <ul
      ref={list}
      className="request-tree"
      role="tree"
      aria-label={t("tree.label")}
      tabIndex={0}
      aria-activedescendant={current !== undefined && index >= from && index < to ? elementId(itemOf(current)) : undefined}
      data-drop-target={(drag?.target?.kind === "in" && drag.target.inside === null) || undefined}
      data-dragging={drag?.moving || undefined}
      onScroll={(event) => {
        const top = event.currentTarget.scrollTop;
        setSight((now) => ({ ...now, top }));
      }}
      onKeyDown={onKey}
      onFocus={() => {
        if (current === undefined && rows[0] !== undefined) onSelect(itemOf(rows[0]));
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        if (event.target === event.currentTarget) onMenu(null, event.clientX, event.clientY);
      }}
    >
      {gap(from)}
      {drawn.map((row, n) => {
        const item = itemOf(row);
        const target = drag?.target;
        return (
          <TreeRow
            key={keyOf(item)}
            row={row}
            index={from + n}
            selected={sameItem(item, selected)}
            drop={
              target?.kind === "in" && row.node.kind === "folder" && target.inside === row.node.id ? "in"
              : target?.kind === "beside" && target.row === keyOf(item) ? (target.after ? "after" : "before")
              : undefined
            }
            onPress={() => {
              onSelect(item);
              press(row, false);
            }}
            onOpen={() => {
              if (item.kind === "request") press(row, true);
            }}
            onMenu={(x, y) => {
              onSelect(item);
              onMenu(row, x, y);
            }}
            onDragStart={(x, y) => setDrag({ item, x, y, moving: false, target: null })}
          />
        );
      })}
      {gap(rows.length - to)}
    </ul>
  );
}

function TreeRow({
  row: { node, depth, open, at, of },
  index,
  selected,
  drop,
  onPress,
  onOpen,
  onMenu,
  onDragStart,
}: {
  row: Row;
  /** Its place among all the rows. */
  index: number;
  selected: boolean;
  /** What is dragged would go in it, or beside it. */
  drop: "in" | "before" | "after" | undefined;
  onPress: () => void;
  onOpen: () => void;
  onMenu: (x: number, y: number) => void;
  onDragStart: (x: number, y: number) => void;
}) {
  const { t } = useTranslation("shell");
  const isFolder = node.kind === "folder";
  const more = t("tree.actions", { name: node.name });
  return (
    <li
      id={elementId(node)}
      // How deep it is, which only the page knows: a custom property, not a size.
      ref={(element) => element?.style.setProperty("--depth", String(depth))}
      role="treeitem"
      aria-level={depth + 1}
      aria-posinset={at}
      aria-setsize={of}
      aria-selected={selected}
      aria-expanded={open ?? undefined}
      className="tree-row"
      data-row={index}
      data-drop={drop}
      title={isFolder ? (node.team ?? node.name) : node.url === "" ? node.name : t("tree.requestTitle", { name: node.name, method: node.method, url: node.url })}
      onClick={onPress}
      onDoubleClick={onOpen}
      onContextMenu={(event) => {
        event.preventDefault();
        event.stopPropagation();
        onMenu(event.clientX, event.clientY);
      }}
      onPointerDown={(event) => {
        if (event.button === 0) onDragStart(event.clientX, event.clientY);
      }}
    >
      {isFolder ? (
        <>
          <Icon name={open === true ? "chevronOpen" : "chevronClosed"} />
          <Icon name={node.team !== null ? "team" : open === true ? "folderOpen" : "folder"} />
        </>
      ) : (
        <span className="tree-method">{node.problem === null ? node.method : <Icon name="broken" />}</span>
      )}
      <span className="tree-name">{node.name}</span>
      {node.problem !== null && <span className="tree-broken">{t("tree.broken")}</span>}
      <button
        type="button"
        className="icon-button row-action"
        tabIndex={-1}
        aria-label={more}
        title={more}
        onPointerDown={(event) => event.stopPropagation()}
        onDoubleClick={(event) => event.stopPropagation()}
        onClick={(event) => {
          event.stopPropagation();
          const box = event.currentTarget.getBoundingClientRect();
          onMenu(box.left, box.bottom);
        }}
      >
        <Icon name="more" />
      </button>
    </li>
  );
}
