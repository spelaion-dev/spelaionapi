import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { dayText, hourText, whenText } from "../amounts";
import type { CallEndItem, CallItem } from "../bindings";
import { errorText } from "../errorText";
import { byDay, type Day } from "../historyDays";
import { shownKeys } from "../keymap";
import { rovingStop, rovingTarget } from "../roving";
import { type Tone, toneOf } from "../sends";
import { useCalls } from "../useCalls";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icons";

/** The side panel's MCP agents: what each agent asked for, by days, the last one first, also what it
 *  was refused. One opens in its place, to say all that was written of it. It only reads: what an
 *  agent may use is not decided here. */
export function AgentsPanel({
  asked,
  onAnswered,
  onSettings,
  onHide,
}: {
  /** Not 0 while its command waits for the list to have the focus. */
  asked: number;
  onAnswered: () => void;
  onSettings: () => void;
  onHide: () => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const { calls, more, error, refresh, older } = useCalls();
  const [focused, setFocused] = useState<number | null>(null);
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const panel = useId();
  const again = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const isRead = calls !== null || error !== null;
  /** Whether it was already read when its command was run: then it is read again. */
  const wasRead = useRef(isRead);
  useEffect(() => {
    if (asked !== 0 && wasRead.current) refresh();
  }, [asked, refresh]);
  useEffect(() => {
    wasRead.current = isRead;
  }, [isRead]);
  // The list may be read after the command was run.
  useEffect(() => {
    if (asked === 0 || !isRead) return;
    (list.current?.querySelector<HTMLButtonElement>(".history-row[tabindex='0']") ?? again.current)?.focus();
    onAnswered();
  }, [asked, isRead, onAnswered]);

  const stop = rovingStop((calls ?? []).map(({ id }) => id), focused, null);
  const now = Date.now();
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
  const ending = (end: CallEndItem): { readonly text: string; readonly tone: Tone; readonly why: string | null } => {
    switch (end.kind) {
      case "answered":
        return { text: String(end.status), tone: toneOf(end.status), why: null };
      case "listed":
        return { text: t("agents.listed"), tone: "plain", why: null };
      case "failed":
        return { text: t("agents.failed"), tone: "bad", why: end.detail };
      case "refused":
        return { text: t("agents.refused"), tone: "warning", why: end.detail };
      case "notSaid":
        return { text: t("agents.notSaid"), tone: "plain", why: t("agents.notSaidText") };
      default: {
        const unknown: never = end;
        return unknown;
      }
    }
  };
  const toggle = (id: number) =>
    setOpen((before) => {
      const after = new Set(before);
      if (!after.delete(id)) after.add(id);
      return after;
    });
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const rows = [...event.currentTarget.querySelectorAll<HTMLButtonElement>(".history-row")];
    const at = rows.findIndex((row) => row === document.activeElement);
    if (at < 0) return;
    const to = rovingTarget(event.key, at, rows.length, "vertical");
    if (to === null) return;
    event.preventDefault();
    rows[to]?.focus();
  };
  const row = (call: CallItem) => {
    const { text, tone, why } = ending(call.end);
    const isOpen = open.has(call.id);
    const details = `${panel}-call-${call.id}`;
    const said: readonly (readonly [string, string | null | undefined])[] = [
      [t("agents.request"), call.request],
      [t("agents.environment"), call.environment],
      [t("agents.why"), why],
      [t("agents.tool"), call.tool],
      [t("agents.client"), call.client],
      [t("agents.when"), whenText(call.at, i18n.language)],
    ];
    return (
      <li key={call.id}>
        <button
          type="button"
          className="history-row"
          tabIndex={call.id === stop ? 0 : -1}
          aria-expanded={isOpen}
          aria-controls={isOpen ? details : undefined}
          onFocus={() => setFocused(call.id)}
          onClick={() => toggle(call.id)}
        >
          <span className="history-request">
            <span className="tree-name">{call.request?.trim() ? call.request : call.tool}</span>
          </span>
          <span className="history-detail">
            <span className="history-outcome" data-tone={tone}>
              {text}
            </span>
            <span>{hourText(call.at, i18n.language)}</span>
            {call.environment != null && <span className="tree-name">{call.environment}</span>}
          </span>
        </button>
        {isOpen && (
          <dl id={details} className="call-details">
            {said.map(([name, value]) => (value == null ? null : (
              <div key={name}>
                <dt>{name}</dt>
                <dd>{value}</dd>
              </div>
            )))}
          </dl>
        )}
      </li>
    );
  };
  const hide = t("sidePanel.hide");
  const hideKeys = shownKeys("toggle_side_panel");
  return (
    <aside className="sidebar" aria-labelledby="side-panel-title">
      <header className="sidebar-header">
        <h2 id="side-panel-title" className="sidebar-title">
          {t("views.agents")}
        </h2>
        <button ref={again} type="button" className="icon-button" aria-label={t("agents.refresh")} title={t("agents.refresh")} onClick={refresh}>
          <Icon name="refresh" />
        </button>
        <button type="button" className="icon-button" aria-label={t("agents.settings")} title={t("agents.settings")} onClick={onSettings}>
          <Icon name="settings" />
        </button>
        <button type="button" className="icon-button" aria-label={hide} title={hideKeys === "" ? hide : t("withShortcut", { label: hide, shortcut: hideKeys })} onClick={onHide}>
          <Icon name="hideSidePanel" />
        </button>
      </header>
      {calls !== null && calls.length === 0 && <EmptyState title={t("agents.empty")} text={t("agents.emptyText")} />}
      {calls !== null && calls.length > 0 && (
        <div ref={list} className="history-list" role="group" aria-label={t("agents.label")} onKeyDown={onKeyDown}>
          {byDay(calls, now).map(({ key, day, sends }) => {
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
            <button type="button" className="button history-older" onClick={older}>
              {t("agents.older")}
            </button>
          )}
        </div>
      )}
      {error !== null && (
        <div className="sidebar-problems">
          <p className="sidebar-problem" role="alert">
            <Icon name="error" />
            <span>{t("errors.audit", { detail: errorText(t, error) })}</span>
          </p>
        </div>
      )}
    </aside>
  );
}
