import { type KeyboardEvent, type ReactNode, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { HitItem_Serialize as Hit, TargetItem as Target } from "../bindings";
import { errorText } from "../errorText";
import { type CommandId, filtered, keysNow, keysOf, shownKeys } from "../keymap";
import { useFinder } from "../useFinder";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Segmented } from "./Segmented";

/** What the palette looks for: commands, what is called so, or what has it written inside. */
export type PaletteMode = "commands" | "names" | "inside";
const MODES = ["commands", "names", "inside"] as const satisfies readonly PaletteMode[];

/** The command that opens the palette in each mode. */
const OPENS: Readonly<Record<PaletteMode, CommandId>> = { commands: "command_palette", names: "go_to", inside: "search_inside" };

/** A line of the list. */
type Line = {
  readonly key: string;
  /** Whether it can do nothing now. */
  readonly disabled: boolean;
  readonly shows: ReactNode;
  readonly run: () => void;
};

/** The command palette: every command of the app, found by the words typed, each with its keys. In
 *  its other modes the core finds requests, folders and environments, by what they are called or
 *  by what they have written. The arrows move, Enter runs or opens the one selected, Escape closes,
 *  and the keys that open it in another mode change to that one. A command that can do nothing now
 *  says why. */
export function CommandPalette({
  mode,
  unavailable,
  isOn,
  onMode,
  onCancel,
  onRun,
  onGoTo,
}: {
  mode: PaletteMode;
  /** Why a command can do nothing now; `null` when it can. */
  unavailable: (id: CommandId) => string | null;
  /** Whether what a command turns on and off is on; `null` when it does not. */
  isOn: (id: CommandId) => boolean | null;
  onMode: (mode: PaletteMode) => void;
  onCancel: () => void;
  onRun: (id: CommandId) => void;
  onGoTo: (target: Target) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(0);
  const { found, isOfNow, problem, once } = useFinder(query, mode === "commands" ? null : mode);

  const lines = ((): readonly Line[] => {
    if (mode !== "commands")
      return (found?.hits.first ?? []).map((hit) => ({
        key: `${hit.target.kind}:${hit.target.id}`,
        disabled: false,
        shows: <HitLine hit={hit} />,
        run: () => onGoTo(hit.target),
      }));
    const title = (command: CommandId) => t(`palette.commands.${command}`);
    return filtered(query, title).map((command) => {
      const why = unavailable(command.id);
      const on = isOn(command.id);
      const state = on === null ? "" : t(on ? "palette.on" : "palette.off");
      return {
        key: command.id,
        disabled: why !== null,
        shows: (
          <>
            <span className="palette-title">{title(command.id)}</span>
            <span className="palette-keys">{why ?? [state, shownKeys(command.id)].filter((part) => part !== "").join(" · ")}</span>
          </>
        ),
        run: () => {
          if (why === null) onRun(command.id);
        },
      };
    });
  })();
  const index = Math.min(selected, Math.max(lines.length - 1, 0));
  const optionId = (line: Line) => `${id}-${line.key}`;
  const select = (to: number) => {
    setSelected(to);
    const line = lines[to];
    if (line) document.getElementById(optionId(line))?.scrollIntoView({ block: "nearest" });
  };
  const change = (to: PaletteMode) => {
    setSelected(0);
    onMode(to);
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (lines.length > 0) select((index + (event.key === "ArrowDown" ? 1 : -1) + lines.length) % lines.length);
    } else if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      if (event.repeat) return;
      if (mode === "commands" || isOfNow) lines[index]?.run();
      else
        once(({ hits }) => {
          const [first] = hits.first;
          if (first !== undefined) onGoTo(first.target);
        });
    }
  };

  const said = ((): string | null => {
    if (mode === "commands") return lines.length === 0 ? t("palette.none") : null;
    if (problem !== null) return errorText(t, problem);
    if (mode === "inside" && query.trim() === "") return t("finder.start");
    if (found === null) return null;
    const { first, total } = found.hits;
    if (total === 0) return t(`finder.none.${mode}`);
    return total > first.length ? t("finder.first", { shown: first.length, total }) : null;
  })();
  const title = mode === "commands" ? t("palette.title") : t(`finder.title.${mode}`);
  return (
    <Dialog
      title={title}
      size="md"
      onCancel={onCancel}
      onKeyDown={(event) => {
        const keys = keysOf(event.nativeEvent);
        const to = keys === null ? undefined : MODES.find((one) => keysNow(OPENS[one]) === keys);
        if (to === undefined) return;
        event.preventDefault();
        change(to);
      }}
    >
      <Segmented className="palette-modes" label={t("finder.mode")} value={mode} options={MODES.map((one) => [one, t(`finder.modes.${one}`)] as const)} onChange={change} />
      <input
        className="input palette-search"
        data-autofocus
        role="combobox"
        aria-expanded={lines.length > 0}
        aria-controls={`${id}-list`}
        aria-activedescendant={lines[index] && optionId(lines[index])}
        aria-label={mode === "commands" ? t("palette.search") : t(`finder.search.${mode}`)}
        placeholder={mode === "commands" ? t("palette.search") : t(`finder.search.${mode}`)}
        value={query}
        spellCheck={false}
        onChange={(event) => {
          setQuery(event.target.value);
          setSelected(0);
        }}
        onKeyDown={onKey}
      />
      {lines.length > 0 && (
        <ul id={`${id}-list`} className="palette-list" role="listbox" aria-label={title} tabIndex={-1}>
          {lines.map((line, at) => (
            <li
              key={line.key}
              id={optionId(line)}
              role="option"
              aria-selected={at === index}
              aria-disabled={line.disabled || undefined}
              className={at === index ? "palette-item palette-item-selected" : "palette-item"}
              // The palette opening under a still pointer sends a move of no distance: only a real
              // one selects, or Enter would run what happened to be there.
              onMouseMove={(event) => {
                if (event.movementX !== 0 || event.movementY !== 0) setSelected(at);
              }}
              onClick={line.run}
            >
              {line.shows}
            </li>
          ))}
        </ul>
      )}
      {said !== null && (
        <p className="field-help palette-none" role="status">
          {said}
        </p>
      )}
    </Dialog>
  );
}

/** What was found, as the tree draws it, with its folders and where it has what is looked for. */
function HitLine({ hit: { target, name, above, method, address, place } }: { hit: Hit }) {
  const { t } = useTranslation("shell");
  const icon = target.kind === "environment" ? "environment" : target.kind === "folder" ? (target.id.startsWith("/") && above.length === 0 ? "team" : "folder") : "broken";
  const more = place !== null && place.others > 0 ? t("finder.others", { others: place.others }) : null;
  return (
    <>
      <span className="tree-method">{method ?? <Icon name={icon} />}</span>
      <span className="palette-title palette-hit">
        <span>{name}</span>
        {place !== null ? (
          <span className="palette-detail">
            {t(`finder.parts.${place.part}`)} · <span className="palette-code">{place.line}</span>
          </span>
        ) : (
          address !== null && <span className="palette-detail palette-code">{address}</span>
        )}
      </span>
      {more !== null && <span className="palette-detail palette-more">{more}</span>}
      <span className="palette-detail palette-above">{target.kind === "environment" ? [...above, t("finder.environment")].join(" / ") : above.join(" / ")}</span>
    </>
  );
}
