import { type KeyboardEvent, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandId, type CommandSpec, filtered, shownKeys } from "../keymap";
import { Dialog } from "./Dialog";

/** The command palette: every command of the app, found by the words typed, each with its keys.
 *  The arrows move, Enter runs the one selected, Escape closes. A command that can do nothing now
 *  says why. */
export function CommandPalette({
  unavailable,
  onCancel,
  onRun,
}: {
  /** Why a command can do nothing now; `null` when it can. */
  unavailable: (id: CommandId) => string | null;
  onCancel: () => void;
  onRun: (id: CommandId) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const title = (command: CommandId) => t(`palette.commands.${command}`);
  const found = filtered(query, title);
  const index = Math.min(selected, Math.max(found.length - 1, 0));
  const current = found[index];
  const optionId = (command: CommandSpec) => `${id}-${command.id}`;
  const run = (command: CommandSpec) => {
    if (unavailable(command.id) === null) onRun(command.id);
  };
  const select = (to: number) => {
    setSelected(to);
    const command = found[to];
    if (command) document.getElementById(optionId(command))?.scrollIntoView({ block: "nearest" });
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (found.length > 0) select((index + (event.key === "ArrowDown" ? 1 : -1) + found.length) % found.length);
    } else if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      if (current) run(current);
    }
  };
  return (
    <Dialog title={t("palette.title")} size="md" onCancel={onCancel}>
      <input
        className="input palette-search"
        data-autofocus
        role="combobox"
        aria-expanded={found.length > 0}
        aria-controls={`${id}-list`}
        aria-activedescendant={current ? optionId(current) : undefined}
        aria-label={t("palette.search")}
        placeholder={t("palette.search")}
        value={query}
        spellCheck={false}
        onChange={(event) => {
          setQuery(event.target.value);
          setSelected(0);
        }}
        onKeyDown={onKey}
      />
      {found.length === 0 ? (
        <p className="field-help palette-none" role="status">
          {t("palette.none")}
        </p>
      ) : (
        <ul id={`${id}-list`} className="palette-list" role="listbox" aria-label={t("palette.title")}>
          {found.map((command, at) => {
            const why = unavailable(command.id);
            return (
              <li
                key={command.id}
                id={optionId(command)}
                role="option"
                aria-selected={at === index}
                aria-disabled={why === null ? undefined : true}
                className={at === index ? "palette-item palette-item-selected" : "palette-item"}
                // The palette opening under a still pointer sends a move of no distance: only a real
                // one selects, or Enter would run what happened to be there.
                onMouseMove={(event) => {
                  if (event.movementX !== 0 || event.movementY !== 0) setSelected(at);
                }}
                onClick={() => run(command)}
              >
                <span className="palette-title">{title(command.id)}</span>
                <span className="palette-keys">{why ?? shownKeys(command.id)}</span>
              </li>
            );
          })}
        </ul>
      )}
    </Dialog>
  );
}
