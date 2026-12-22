import { useTranslation } from "react-i18next";
import { shownKeys } from "../keymap";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icons";

/** The side panel's Requests: the requests of the folders the person has open. None can be
 *  opened yet, so it says so and offers a new one. */
export function RequestsPanel({ onNew, onHide }: { onNew: () => void; onHide: () => void }) {
  const { t } = useTranslation("shell");
  const add = t("palette.commands.new_request");
  const hide = t("sidePanel.hide");
  const addKeys = shownKeys("new_request");
  const hideKeys = shownKeys("toggle_side_panel");
  return (
    <aside className="sidebar" aria-labelledby="side-panel-title">
      <header className="sidebar-header">
        <h2 id="side-panel-title" className="sidebar-title">
          {t("views.requests")}
        </h2>
        <button type="button" className="icon-button" aria-label={add} title={addKeys === "" ? add : t("withShortcut", { label: add, shortcut: addKeys })} onClick={onNew}>
          <Icon name="add" />
        </button>
        <button type="button" className="icon-button" aria-label={hide} title={hideKeys === "" ? hide : t("withShortcut", { label: hide, shortcut: hideKeys })} onClick={onHide}>
          <Icon name="hideSidePanel" />
        </button>
      </header>
      <EmptyState title={t("sidePanel.empty")} text={t("sidePanel.emptyText")} />
    </aside>
  );
}
