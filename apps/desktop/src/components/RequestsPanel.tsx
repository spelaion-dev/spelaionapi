import { type KeyboardEvent, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { fileProblemText } from "../errorText";
import { type CommandId, shownKeys } from "../keymap";
import { choosing, chosenIn, chosenKeys, keyOf, requestCount, type Row, rowsOf, spotNext, type Tree, type TreeView, withAllTo, withClosed, withOther, wordsOf } from "../tree";
import type { Doing } from "../useRequests";
import { EmptyState } from "./EmptyState";
import { Icon, type IconName } from "./Icons";
import { Menu, type MenuItem } from "./Menu";
import { RequestTree, type TreeActions } from "./RequestTree";

/** The side panel's Requests: the saved ones, in their collections and folders, with a filter. */
export function RequestsPanel({
  tree,
  view,
  problem,
  doing,
  actions,
  onView,
  onNew,
  onImport,
  onHide,
}: {
  /** `null` until it is read. */
  tree: Tree | null;
  view: TreeView;
  /** What could not be done, in words. */
  problem: string | null;
  /** What goes on, when it is not soon done. */
  doing: Doing | null;
  actions: TreeActions;
  onView: (change: (now: TreeView) => TreeView) => void;
  onNew: () => void;
  onImport: () => void;
  onHide: () => void;
}) {
  const { t } = useTranslation("shell");
  const list = useRef<HTMLUListElement>(null);
  const [menu, setMenu] = useState<{ readonly row: Row | null; readonly x: number; readonly y: number } | null>(null);
  const { filter, open, selected } = view;
  const words = useMemo(() => wordsOf(filter), [filter]);
  const rows = useMemo(() => (tree === null ? [] : rowsOf(tree, open, words)), [tree, open, words]);
  const chosen = useMemo(() => chosenKeys(view), [view]);
  const items = useMemo(() => (tree === null ? [] : chosenIn(tree, view)), [tree, view]);
  const node = selected === null ? undefined : tree?.nodes.get(keyOf(selected));

  const onToggle = (folder: string, toOpen: boolean) =>
    onView((now) => (toOpen ? { ...now, open: new Set([...now.open, folder]) } : withClosed(now, folder)));
  /** What a filter hides is no longer chosen with the others. */
  const onFilter = (to: string) => onView((now) => ({ ...choosing(now, now.passing || now.selected === null ? [] : [now.selected]), filter: to }));
  const onFilterKey = (event: KeyboardEvent) => {
    // With one of these it is a key of the app: Ctrl+Enter sends.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === "Escape" && filter !== "") {
      event.preventDefault();
      onFilter("");
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      list.current?.focus();
    } else if (event.key === "Enter" && !event.nativeEvent.isComposing && !event.repeat) {
      event.preventDefault();
      const requests = rows.flatMap((row) => (row.node.kind === "request" ? [row.node] : []));
      const target = requests.find(({ id }) => selected?.kind === "request" && id === selected.id) ?? requests[0];
      if (target === undefined) return;
      onView((now) => choosing(now, [{ kind: "request", id: target.id }]));
      actions.open(target.id, true);
    }
  };

  /** Whether the menu of a row is of all that is chosen. */
  const isSeveral = (row: Row) => items.length > 1 && chosen.has(keyOf(row.node));
  const menuName = (row: Row | null) => {
    if (row === null) return t("tree.label");
    return isSeveral(row) ? t("tree.actionsOfAll", { count: items.length }) : t("tree.actions", { name: row.node.name });
  };
  const menuItems = (row: Row | null): readonly MenuItem[] => {
    const collection: MenuItem = { id: "newCollection", label: t("palette.commands.new_collection"), onSelect: () => actions.newFolder(null) };
    const postman: MenuItem = { id: "importPostman", label: t("palette.commands.import_postman"), onSelect: onImport };
    const openFolder: MenuItem = { id: "openFolder", label: t("palette.commands.open_folder"), onSelect: actions.openFolder };
    const alphabetical = (inside: string | null, ordered: boolean): MenuItem => ({
      id: "alphabetical",
      label: t("tree.sort"),
      separatorBefore: true,
      disabled: !ordered,
      onSelect: () => actions.sort(inside),
    });
    if (row === null) return [collection, postman, openFolder, alphabetical(null, tree?.ordered === true)];
    /** What is done with one and with several. */
    const withAll = (all: typeof items): readonly MenuItem[] => {
      // What a file that does not load says is not known, so it is not written again.
      const broken = all.some((one) => tree?.nodes.get(keyOf(one))?.problem !== null);
      const next = (by: -1 | 1, label: string): MenuItem => {
        const spot = tree === null || broken ? null : spotNext(tree, all, by);
        return { id: by < 0 ? "up" : "down", label, disabled: spot === null, onSelect: () => spot && actions.place(all, spot) };
      };
      return [
        { id: "duplicate", label: t("tree.duplicate"), disabled: broken, onSelect: () => actions.duplicate(all) },
        { id: "move", label: t("tree.move"), onSelect: () => actions.move(all) },
        next(-1, t("tree.up")),
        next(1, t("tree.down")),
      ];
    };
    const remove = (all: typeof items): MenuItem => ({ id: "delete", label: t("tree.delete"), separatorBefore: true, danger: true, onSelect: () => actions.remove(all) });
    if (isSeveral(row)) return [...withAll(items), remove(items)];
    const { kind, id, problem } = row.node;
    if (row.node.kind === "folder" && row.node.team !== null) {
      const away = problem !== null;
      return [
        { id: "newCollection", label: t("palette.commands.new_collection"), disabled: away, onSelect: () => actions.newFolder(id) },
        { id: "newEnvironment", label: t("environment.new"), disabled: away, onSelect: () => actions.newEnvironment(id) },
        { id: "review", label: t("folders.reviewIt"), separatorBefore: true, disabled: away, onSelect: () => actions.review(id) },
        { id: "stopTrusting", label: t("folders.stopTrusting"), disabled: away, onSelect: () => actions.stopTrusting(id) },
        alphabetical(id, row.node.ordered),
        { id: "closeFolder", label: t("folders.close"), separatorBefore: true, onSelect: () => actions.closeFolder(id) },
      ];
    }
    const item = { kind, id };
    const broken = problem !== null;
    const first: readonly MenuItem[] =
      kind === "request"
        ? [{ id: "open", label: t("tree.open"), disabled: broken, onSelect: () => actions.open(id, true) }]
        : [
            { id: "newRequest", label: t("tree.newRequest"), onSelect: () => actions.newRequest(id) },
            { id: "newFolder", label: t("tree.newFolder"), onSelect: () => actions.newFolder(id) },
          ];
    return [
      ...first,
      { id: "rename", label: t("tree.rename"), separatorBefore: true, disabled: broken, onSelect: () => actions.rename(item) },
      ...withAll([item]),
      ...(row.node.kind === "folder" ? [alphabetical(id, row.node.ordered)] : []),
      ...(kind === "folder" ? [{ id: "documentation", label: t("request.documentation"), separatorBefore: true, disabled: broken, onSelect: () => actions.document(id) }] : []),
      ...(kind === "folder" ? [{ id: "copyK6", label: t("tree.copyK6"), onSelect: () => actions.copyK6(id) }] : []),
      remove([item]),
    ];
  };

  const button = (command: CommandId, icon: IconName, label: string, onClick: () => void) => {
    const keys = shownKeys(command);
    return (
      <button type="button" className="icon-button" aria-label={label} title={keys === "" ? label : t("withShortcut", { label, shortcut: keys })} onClick={onClick}>
        <Icon name={icon} />
      </button>
    );
  };
  const saveKeys = shownKeys("save_request");
  const filterKeys = shownKeys("filter_requests");
  const filterLabel = t("tree.filter");
  const alerts = [problem, ...(tree?.problems ?? []).map((one) => fileProblemText(t, one))].filter((one) => one !== null);
  return (
    <aside className="sidebar" aria-labelledby="side-panel-title">
      <header className="sidebar-header">
        <h2 id="side-panel-title" className="sidebar-title">
          {t("views.requests")}
        </h2>
        {button("new_request", "add", t("palette.commands.new_request"), onNew)}
        {button("new_collection", "addFolder", t("palette.commands.new_collection"), () => actions.newFolder(null))}
        {button("open_folder", "team", t("palette.commands.open_folder"), actions.openFolder)}
        {button("toggle_side_panel", "hideSidePanel", t("sidePanel.hide"), onHide)}
      </header>
      {tree !== null && tree.collections.length === 0 && (
        <EmptyState title={t("sidePanel.empty")} text={saveKeys === "" ? t("sidePanel.emptyText") : t("sidePanel.emptyTextKeys", { keys: saveKeys })} />
      )}
      {tree !== null && tree.collections.length > 0 && (
        <>
          <div className="tree-filter">
            <Icon name="search" />
            <input
              type="text"
              className="tree-filter-field"
              aria-label={filterLabel}
              placeholder={filterKeys === "" ? filterLabel : t("withShortcut", { label: filterLabel, shortcut: filterKeys })}
              spellCheck={false}
              autoComplete="off"
              value={filter}
              onChange={(event) => {
                const { value } = event.target;
                onFilter(value);
              }}
              onKeyDown={onFilterKey}
            />
          </div>
          <p className="tree-count" role="status">
            {[words.length > 0 && t("tree.found", { count: requestCount(rows), total: tree.count }), items.length > 1 && t("tree.chosen", { count: items.length }), doing !== null && (doing.count > 1 ? t("tree.doingSeveral", doing) : t("tree.doing"))].filter(Boolean).join(" · ")}
          </p>
          <RequestTree
            handle={list}
            tree={tree}
            rows={rows}
            selected={selected}
            chosen={chosen}
            items={items}
            filtering={words.length > 0}
            actions={actions}
            onSelect={(item) => onView((now) => choosing(now, [item]))}
            onSelectTo={(item) => onView((now) => withAllTo(now, rows, item))}
            onSelectAlso={(item) => onView((now) => withOther(now, item))}
            onToggle={onToggle}
            onMenu={(row, x, y) => setMenu({ row, x, y })}
          />
        </>
      )}
      {(alerts.length > 0 || node?.problem) && (
        <div className="sidebar-problems">
          {alerts.map((text) => (
            <p key={text} className="sidebar-problem" role="alert">
              <Icon name="error" />
              <span>{text}</span>
            </p>
          ))}
          {node?.problem && (
            <p className="sidebar-problem" role="status">
              <Icon name="error" />
              <span>{fileProblemText(t, node.problem)}</span>
            </p>
          )}
        </div>
      )}
      {menu && (
        <Menu x={menu.x} y={menu.y} label={menuName(menu.row)} items={menuItems(menu.row)} onClose={() => setMenu(null)} />
      )}
    </aside>
  );
}
