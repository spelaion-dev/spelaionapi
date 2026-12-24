import { useTranslation } from "react-i18next";
import { type CommandId, shownKeys } from "../keymap";

/** The welcome commands, the first the primary one: each is a command of the palette, named as
 *  it names it and run as it runs it. */
const ACTIONS: readonly CommandId[] = ["new_request", "paste_curl", "import_postman", "open_settings"];

/** The workspace with no tab open: a centered column straight on the window, with no panel. The
 *  title, one sentence, the welcome commands at `--control-lg` (New request primary, each with
 *  its keys inside it when it has some) and one muted line of the palette's and the side panel's
 *  keys. */
export function WelcomeScreen({ onCommand }: { onCommand: (id: CommandId) => void }) {
  const { t } = useTranslation("shell");
  const palette = shownKeys("command_palette");
  const sidePanel = shownKeys("toggle_side_panel");
  return (
    <section className="welcome" aria-labelledby="welcome-title">
      <h2 id="welcome-title" className="welcome-title">
        {t("welcome.title")}
      </h2>
      <p className="welcome-text">{t("welcome.text")}</p>
      <div className="welcome-actions">
        {ACTIONS.map((id, index) => {
          const keys = shownKeys(id);
          return (
            <button
              key={id}
              type="button"
              className={index === 0 ? "button button-lg button-primary welcome-action" : "button button-lg welcome-action"}
              onClick={() => onCommand(id)}
            >
              <span className="welcome-action-label">{t(`palette.commands.${id}`)}</span>
              {keys !== "" && (
                <kbd className="welcome-key" aria-hidden="true">
                  {keys}
                </kbd>
              )}
            </button>
          );
        })}
      </div>
      {palette !== "" && sidePanel !== "" && <p className="welcome-keys">{t("welcome.keys", { palette, sidePanel })}</p>}
    </section>
  );
}
