import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { dayText, hourText, timeText } from "../amounts";
import type { ListedItem } from "../bindings";
import { errorText } from "../errorText";
import { byDay, type Day } from "../historyDays";
import { shownKeys } from "../keymap";
import { rovingStop, rovingTarget } from "../roving";
import { type Tone, toneOf } from "../sends";
import type { HistoryState } from "../useHistory";
import { EmptyState } from "./EmptyState";
import { UnverifiedMark } from "./EnvironmentPicker";
import { Icon } from "./Icons";
import { Menu } from "./Menu";

/** The side panel's History: what was sent, by days, the last one first; all of it, or what is
 *  looked for, or what one saved request sent. Opening one shows its request and its answer in a
 *  tab, and sends nothing. */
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
  const { sends, more, error, text, of, isSought, isCurrent } = history;
  const panel = useId();
  const ids = (sends ?? []).map(({ id }) => id);
  const stop = rovingStop(ids, focused, null);
  const list = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const focusList = () => list.current?.querySelector<HTMLButtonElement>(".history-row[tabindex='0']")?.focus();
  // The list may be read after the command was run.
  useEffect(() => {
    if (asked === 0 || !isCurrent) return;
    if (list.current === null) field.current?.focus();
    else focusList();
    onAnswered();
  }, [asked, isCurrent, onAnswered]);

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
  const dayName = (day: Day): string => {
    switch (day.kind) {
      case "today":
      case "yesterday":
        return t(`history.${day.kind}`);
      case "before":
        return dayText(day.at, now, i18n.language);
      default: {
        const unknown: never = day;
        return unknown;
      }
    }
  };
  const onFieldKey = (event: KeyboardEvent) => {
    // With one of these it is a key of the app: Ctrl+Enter sends.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === "Escape" && text !== "") {
      event.preventDefault();
      history.setText("");
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      focusList();
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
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
  const row = (send: ListedItem) => {
    const { text, tone } = outcome(send);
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
            <span>{hourText(send.at, i18n.language)}</span>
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
  };
  const hide = t("sidePanel.hide");
  const hideKeys = shownKeys("toggle_side_panel");
  const now = Date.now();
  const isEmpty = sends !== null && sends.length === 0;
  /** Nothing was sent, or it was all deleted: there is nothing to look for either. */
  const hasNothing = isEmpty && !isSought && text === "" && of === null;
  return (
    <aside className="sidebar" aria-labelledby="side-panel-title">
      <header className="sidebar-header">
        <h2 id="side-panel-title" className="sidebar-title">
          {t("views.history")}
        </h2>
        <button type="button" className="icon-button" aria-label={t("history.clear")} title={t("history.clear")} disabled={sends === null || hasNothing} onClick={onClear}>
          <Icon name="clear" />
        </button>
        <button type="button" className="icon-button" aria-label={hide} title={hideKeys === "" ? hide : t("withShortcut", { label: hide, shortcut: hideKeys })} onClick={onHide}>
          <Icon name="hideSidePanel" />
        </button>
      </header>
      {hasNothing && <EmptyState title={t("history.empty")} text={t("history.emptyText")} />}
      {sends !== null && !hasNothing && (
        <>
          <div className="tree-filter">
            <Icon name="search" />
            <input
              ref={field}
              type="text"
              className="tree-filter-field"
              aria-label={t("history.search")}
              title={t("history.search")}
              placeholder={t("history.searchExample")}
              spellCheck={false}
              autoComplete="off"
              value={text}
              onChange={(event) => history.setText(event.target.value)}
              onKeyDown={onFieldKey}
            />
          </div>
          {of !== null && (
            <p className="history-of">
              <span>{t("history.of", { name: of.name })}</span>
              <button
                type="button"
                className="icon-button"
                aria-label={t("history.ofAll")}
                title={t("history.ofAll")}
                onClick={() => {
                  field.current?.focus();
                  history.showOnly(null);
                }}
              >
                <Icon name="remove" />
              </button>
            </p>
          )}
          <p className="tree-count" role="status">
            {isSought && (isEmpty ? t("history.nothingFound") : t(more ? "history.foundLast" : "history.found", { amount: sends.length }))}
          </p>
        </>
      )}
      {sends !== null && !isEmpty && (
        <div ref={list} className="history-list" role="group" aria-label={t("history.label")} onKeyDown={onKeyDown}>
          {byDay(sends, now).map(({ key, day, sends }) => {
            const title = `${panel}-${key}`;
            return (
              <section key={key} aria-labelledby={title}>
                <h3 id={title} className="history-day">
                  {dayName(day)}
                </h3>
                <ul className="history-sends">{sends.map(row)}</ul>
              </section>
            );
          })}
          {more && (
            <button type="button" className="button history-older" onClick={history.older}>
              {t("history.older")}
            </button>
          )}
        </div>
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
