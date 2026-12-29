import { useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { shownKeys } from "../keymap";
import { rovingStop, rovingTarget } from "../roving";
import type { SidePanel, View } from "../sidePanel";
import { Icon } from "./Icons";

/** The bar's buttons, top to bottom. */
type Item = View | "settings";
const ITEMS: readonly Item[] = ["requests", "history", "agents", "settings"];

/** The views of the side panel, one button each; the active one is pressed, and pressing it
 *  again hides the panel. Settings sits at the bottom. The bar is a toolbar with one tab stop:
 *  ↑ ↓ Home End move within it, and Tab leaves it for the side panel. */
export function ActivityBar({
  panel,
  settingsOpen,
  onPress,
  onSettings,
}: {
  panel: SidePanel;
  settingsOpen: boolean;
  onPress: (view: View) => void;
  onSettings: () => void;
}) {
  const { t } = useTranslation("shell");
  // The one tab stop: the button last focused, else the open view's, else the first.
  const [focused, setFocused] = useState<Item | null>(null);
  const chosen: Item | null = settingsOpen ? "settings" : panel.kind === "hidden" ? null : panel.kind;
  const stop = rovingStop(ITEMS, focused, chosen);
  const tabStop = (item: Item) => ({
    tabIndex: item === stop ? 0 : -1,
    "data-item": item,
    onFocus: () => setFocused(item),
  });
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const buttons = [...event.currentTarget.querySelectorAll<HTMLButtonElement>(".activity-button")];
    const at = buttons.findIndex((button) => button === document.activeElement);
    const to = rovingTarget(event.key, at, buttons.length, "vertical");
    if (to === null) return;
    event.preventDefault();
    buttons[to]?.focus();
  };
  const withKeys = (label: string, keys: string) => (keys === "" ? label : t("withShortcut", { label, shortcut: keys }));
  const requests = t("views.requests");
  const history = t("views.history");
  const agents = t("views.agents");
  const settings = t("settings.title");
  return (
    <div className="activity-bar" role="toolbar" aria-orientation="vertical" aria-label={t("activityBar")} onKeyDown={onKeyDown}>
      <button
        type="button"
        className="activity-button"
        aria-label={requests}
        title={withKeys(requests, shownKeys("toggle_side_panel"))}
        aria-pressed={panel.kind === "requests"}
        {...tabStop("requests")}
        onClick={() => onPress("requests")}
      >
        <Icon name="requests" size="lg" />
      </button>
      <button
        type="button"
        className="activity-button"
        aria-label={history}
        title={withKeys(history, shownKeys("show_history"))}
        aria-pressed={panel.kind === "history"}
        {...tabStop("history")}
        onClick={() => onPress("history")}
      >
        <Icon name="history" size="lg" />
      </button>
      <button
        type="button"
        className="activity-button"
        aria-label={agents}
        title={withKeys(agents, shownKeys("show_agents"))}
        aria-pressed={panel.kind === "agents"}
        {...tabStop("agents")}
        onClick={() => onPress("agents")}
      >
        <Icon name="agents" size="lg" />
      </button>
      <button
        type="button"
        className="activity-button activity-bottom"
        aria-label={settings}
        title={withKeys(settings, shownKeys("open_settings"))}
        aria-pressed={settingsOpen}
        {...tabStop("settings")}
        onClick={onSettings}
      >
        <Icon name="settings" size="lg" />
      </button>
    </div>
  );
}
