import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { timeText, whenText } from "../amounts";
import type { ListedItem } from "../bindings";
import { errorText } from "../errorText";
import { shownKeys } from "../keymap";
import { rovingStop, rovingTarget } from "../roving";
import { type Tone, toneOf } from "../sends";
import type { HistoryState } from "../useHistory";
import { EmptyState } from "./EmptyState";
import { UnverifiedMark } from "./EnvironmentPicker";
import { Icon } from "./Icons";
import { Menu } from "./Menu";

/** The side panel's History: what was sent, the last one first. Opening one shows its request
 *  and its answer in a tab, and sends nothing. */
export function HistoryPanel({
  history,
  asked,
  onAnswered,
  onOpen,
  onClear,
  onHide,
}: {
  history: HistoryState;
  /** Not 0 while its command waits for the list to have the focus. */
  asked: number;
  onAnswered: () => void;
  onOpen: (id: number) => void;
  /** Asks before the whole of it is deleted. */
  onClear: () => void;
  onHide: () => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const [focused, setFocused] = useState<number | null>(null);
  const [menu, setMenu] = useState<{ readonly send: ListedItem; readonly x: number; readonly y: number } | null>(null);
  const { sends, more, error } = history;
  const ids = (sends ?? []).map(({ id }) => id);
  const stop = rovingStop(ids, focused, null);
  const list = useRef<HTMLUListElement>(null);
  const isRead = sends !== null;
  // The list may be read after the command was run.
  useEffect(() => {
    if (asked === 0 || !isRead) return;
    list.current?.querySelector<HTMLButtonElement>(".history-row[tabindex='0']")?.focus();
    onAnswered();
  }, [asked, isRead, onAnswered]);

  const outcome = ({ outcome }: ListedItem): { readonly text: string; readonly tone: Tone } => {
    switch (outcome.kind) {
      case "answered":
        return { text: String(outcome.status), tone: toneOf(outcome.status) };
      case "failed":
        return { text: t("history.failed"), tone: "bad" };
      case "cancelled":
        return { text: t("history.cancelled"), tone: "plain" };
      default: {
        const unknown: never = outcome;
        return unknown;
      }
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLUListElement>) => {
    const rows = [...event.currentTarget.querySelectorAll<HTMLButtonElement>(".history-row")];
    const at = rows.findIndex((row) => row === document.activeElement);
    if (at < 0) return;
    if (event.key === "Delete") {
      event.preventDefault();
      const id = ids[at];
      // The one that takes its place has the focus from then on.
      (rows[at + 1] ?? rows[at - 1])?.focus();
      if (id !== undefined) history.remove(id);
      return;
    }
    const to = rovingTarget(event.key, at, rows.length, "vertical");
    if (to === null) return;
    event.preventDefault();
    rows[to]?.focus();
  };
  const hide = t("sidePanel.hide");
  const hideKeys = shownKeys("toggle_side_panel");
  return (
    <aside className="sidebar" aria-labelledby="side-panel-title">
      <header className="sidebar-header">
        <h2 id="side-panel-title" className="sidebar-title">
          {t("views.history")}
        </h2>
        <button type="button" className="icon-button" aria-label={t("history.clear")} title={t("history.clear")} disabled={ids.length === 0} onClick={onClear}>
          <Icon name="clear" />
        </button>
        <button type="button" className="icon-button" aria-label={hide} title={hideKeys === "" ? hide : t("withShortcut", { label: hide, shortcut: hideKeys })} onClick={onHide}>
          <Icon name="hideSidePanel" />
        </button>
      </header>
      {sends !== null && sends.length === 0 && <EmptyState title={t("history.empty")} text={t("history.emptyText")} />}
      {sends !== null && sends.length > 0 && (
        <ul ref={list} className="history-list" aria-label={t("history.label")} onKeyDown={onKeyDown}>
          {sends.map((send) => {
            const { text, tone } = outcome(send);
            const when = whenText(send.at, i18n.language);
            return (
              <li key={send.id}>
                <button
                  type="button"
                  className="history-row"
                  tabIndex={send.id === stop ? 0 : -1}
                  title={send.address}
                  onFocus={() => setFocused(send.id)}
                  onClick={() => onOpen(send.id)}
                  onContextMenu={(event) => {
                    event.preventDefault();
                    const { left, bottom } = event.currentTarget.getBoundingClientRect();
                    // With the keyboard there is no pointer: it opens under the row.
                    const byKey = event.clientX === 0 && event.clientY === 0;
                    setMenu({ send, x: byKey ? left : event.clientX, y: byKey ? bottom : event.clientY });
                  }}
                >
                  <span className="history-request">
                    <span className="tree-method">{send.method}</span>
                    <span className="tree-name">{send.address}</span>
                  </span>
                  <span className="history-detail">
                    <span className="history-outcome" data-tone={tone}>
                      {text}
                    </span>
                    <span>{timeText(send.milliseconds, i18n.language)}</span>
                    <span>{when}</span>
                    {send.environment !== null && <span className="tree-name">{send.environment}</span>}
                  </span>
                  {send.unverified && (
                    <span className="history-detail">
                      <UnverifiedMark />
                    </span>
                  )}
                </button>
              </li>
            );
          })}
          {more && (
            <li>
              <button type="button" className="button history-older" onClick={history.older}>
                {t("history.older")}
              </button>
            </li>
          )}
        </ul>
      )}
      {error !== null && (
        <div className="sidebar-problems">
          <p className="sidebar-problem" role="alert">
            <Icon name="error" />
            <span>{errorText(t, error)}</span>
          </p>
        </div>
      )}
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("history.actions", { name: `${menu.send.method} ${menu.send.address}` })}
          items={[
            { id: "open", label: t("history.open"), onSelect: () => onOpen(menu.send.id) },
            { id: "delete", label: t("history.delete"), separatorBefore: true, danger: true, onSelect: () => history.remove(menu.send.id) },
          ]}
          onClose={() => setMenu(null)}
        />
      )}
    </aside>
  );
}
