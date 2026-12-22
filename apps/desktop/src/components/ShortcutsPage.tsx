import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  bindings,
  COMMANDS,
  type CommandId,
  conflictOf,
  isShortcut,
  keysOf,
  keysText,
  onMac,
  ownKeys,
} from "../keymap";
import type { SettingChange, Settings } from "../settings";

/** Settings' Shortcuts: every command with its keys, each changed by pressing the new ones, taken
 *  away, or put back to its default. Two commands never share keys, and the editor's own are
 *  kept. Saved in the settings' `[shortcuts]`, so a change survives a restart. */
export function ShortcutsPage({ settings, onSave }: { settings: Settings; onSave: (change: SettingChange) => void }) {
  const { t } = useTranslation("shell");
  const mac = onMac();
  const current = bindings(settings.shortcuts);
  const [recording, setRecording] = useState<CommandId | null>(null);
  const [message, setMessage] = useState<{ readonly text: string; readonly trouble: boolean } | null>(null);
  const capture = useRef<HTMLButtonElement>(null);
  const title = (id: CommandId) => t(`palette.commands.${id}`);
  useEffect(() => {
    if (recording !== null) capture.current?.focus();
  }, [recording]);

  const set = (id: CommandId, keys: string) => {
    const shown = keysText(keys, mac);
    const conflict = conflictOf(id, keys, current);
    if (conflict === "reserved") {
      setMessage({ text: t("shortcuts.reserved", { keys: shown }), trouble: true });
      return;
    }
    if (conflict !== null) {
      setMessage({ text: t("shortcuts.conflict", { keys: shown, command: title(conflict) }), trouble: true });
      return;
    }
    onSave({ kind: "shortcut", value: { command: id, keys: ownKeys(id, keys) } });
    setMessage({ text: keys === "" ? t("shortcuts.savedNone", { command: title(id) }) : t("shortcuts.saved", { command: title(id), keys: shown }), trouble: false });
  };

  const onCapture = (event: KeyboardEvent<HTMLButtonElement>, id: CommandId) => {
    // Every key goes here while recording: Escape cancels instead of closing Settings.
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape" && !event.ctrlKey && !event.altKey && !event.shiftKey) {
      setRecording(null);
      return;
    }
    const keys = keysOf(event.nativeEvent);
    if (keys === null) return;
    setRecording(null);
    if (!isShortcut(keys)) {
      setMessage({ text: t("shortcuts.notShortcut", { keys: keysText(keys, mac) }), trouble: true });
      return;
    }
    set(id, keys);
  };

  return (
    <>
      <p className="settings-intro">{t("shortcuts.intro")}</p>
      {message !== null && (
        <p className={message.trouble ? "field-error" : "field-help"} role={message.trouble ? "alert" : "status"}>
          {message.text}
        </p>
      )}
      <ul className="shortcut-list">
        {COMMANDS.map((command) => {
          const own = current.get(command.id) ?? "";
          const keys = own !== "" ? keysText(own, mac) : t("palette.noShortcut");
          return (
            <li key={command.id} className="shortcut-item">
              <span className="shortcut-title">{title(command.id)}</span>
              {recording === command.id ? (
                <button ref={capture} type="button" className="button shortcut-capture" onKeyDown={(event) => onCapture(event, command.id)} onBlur={() => setRecording(null)}>
                  {t("shortcuts.press", { command: title(command.id) })}
                </button>
              ) : (
                <span className="shortcut-keys">
                  <kbd>{keys}</kbd>
                </span>
              )}
              <span className="shortcut-actions">
                <button
                  type="button"
                  className="button"
                  aria-label={t("shortcuts.changeOf", { command: title(command.id) })}
                  onClick={() => {
                    setMessage(null);
                    setRecording(command.id);
                  }}
                >
                  {t("shortcuts.change")}
                </button>
                <button type="button" className="button" aria-label={t("shortcuts.removeOf", { command: title(command.id) })} disabled={own === ""} onClick={() => set(command.id, "")}>
                  {t("shortcuts.remove")}
                </button>
                <button type="button" className="button" aria-label={t("shortcuts.resetOf", { command: title(command.id) })} disabled={own === command.keys} onClick={() => set(command.id, command.keys)}>
                  {t("shortcuts.reset")}
                </button>
              </span>
            </li>
          );
        })}
      </ul>
    </>
  );
}
