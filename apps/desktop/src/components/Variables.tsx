import { createContext, type FormEvent, type ReactNode, type Ref, useCallback, useContext, useEffect, useId, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type EnvironmentSaysItem_Serialize as EnvironmentSaysItem } from "../bindings";
import { errorText } from "../errorText";
import type { VariableCommand } from "../keymap";
import { platformOf } from "../platform";
import { hasValue, type Variables, type Worth } from "../useVariables";
import { canBeValue, type FieldTarget, isShown, type Selected, type Spot } from "../variableTarget";
import { Menu, type MenuItem } from "./Menu";
import { WorthText } from "./UsedVariables";

/** How long the pointer rests on a variable before its card shows, and how long the card waits for
 *  the pointer to come into it, in milliseconds. */
const REST = 350;
const LEAVE = 250;

const PLATFORM = platformOf(navigator.userAgent);

const NONE: Worth = { kind: "none" };

/** What a field asks for. They are the same for as long as the window is there. */
export type VariableActions = {
  /** The field has the focus: the commands act on it. */
  readonly focused: (target: FieldTarget) => void;
  /** The pointer is on a variable of the field, or with `null` on none. */
  readonly pointed: (target: FieldTarget, at: { readonly name: string; readonly spot: Spot } | null) => void;
  /** Something was written: a card that only the pointer opened goes away. */
  readonly written: () => void;
  /** Opens the menu of the field at a point, when it has something of its own to offer there. */
  readonly menu: (target: FieldTarget, point: { readonly x: number; readonly y: number }) => boolean;
};

const NOTHING: VariableActions = { focused: () => undefined, pointed: () => undefined, written: () => undefined, menu: () => false };

const Known = createContext<Variables | null>(null);
const Actions = createContext<VariableActions>(NOTHING);

/** What each variable is worth now; `null` while it is not known. */
export const useKnownVariables = () => useContext(Known);
export const useVariableActions = () => useContext(Actions);

/** What the app's commands ask of the field that had the focus last. */
export type VariablesHandle = {
  readonly run: (command: VariableCommand) => void;
  readonly can: (command: VariableCommand) => boolean;
};

type Card = {
  readonly target: FieldTarget;
  readonly name: string;
  readonly spot: Spot;
  /** The person is in it: the pointer leaving does not close it. */
  readonly held: boolean;
};

/** Gives the fields inside what the variables are worth, and shows the card and the menu of the
 *  one that asks. */
export function VariablesProvider({
  variables,
  handle,
  onEditEnvironment,
  onChanged,
  onCaptured,
  onMake,
  children,
}: {
  variables: Variables | null;
  handle: Ref<VariablesHandle>;
  onEditEnvironment: (id: string) => void;
  /** The file of the environment is another now. */
  onChanged: () => Promise<void>;
  /** What was captured is something else now. */
  onCaptured: () => void;
  /** A text is to be a variable of the environment that is chosen. */
  onMake: (selected: Selected) => void;
  children: ReactNode;
}) {
  const { t } = useTranslation("shell");
  const [card, setCard] = useState<Card | null>(null);
  const [menu, setMenu] = useState<{ readonly x: number; readonly y: number; readonly target: FieldTarget } | null>(null);
  const last = useRef<FieldTarget | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const after = useCallback((ms: number, act: () => void) => {
    clearTimeout(timer.current);
    timer.current = setTimeout(act, ms);
  }, []);
  useEffect(() => () => clearTimeout(timer.current), []);
  const leave = useCallback(() => after(LEAVE, () => setCard((now) => (now?.held === true ? now : null))), [after]);
  /** The name that the pointer is on. */
  const pointing = useRef<string | null>(null);

  const environment = variables?.environment ?? null;
  const show = (target: FieldTarget, at: { readonly name: string; readonly spot: Spot }) => {
    clearTimeout(timer.current);
    setCard({ target, ...at, held: true });
  };
  const canMake = (selected: Selected | null): selected is Selected => selected !== null && environment !== null && canBeValue(selected.text);

  const latest = useRef({ show, canMake, onMake });
  latest.current = { show, canMake, onMake };
  useImperativeHandle(handle, () => {
    const target = () => (last.current !== null && isShown(last.current) ? last.current : null);
    return {
      can: (command) => {
        const field = target();
        if (field === null) return false;
        return command === "show_variable" ? field.variable() !== null : latest.current.canMake(field.selected());
      },
      run: (command) => {
        const field = target();
        if (field === null) return;
        if (command === "show_variable") {
          const at = field.variable();
          if (at !== null) latest.current.show(field, at);
          return;
        }
        const selected = field.selected();
        if (latest.current.canMake(selected)) latest.current.onMake(selected);
      },
    };
  }, []);

  const actions = useMemo<VariableActions>(
    () => ({
      focused: (target) => {
        last.current = target;
      },
      pointed: (target, at) => {
        if (at === null) {
          if (pointing.current !== null) leave();
          pointing.current = null;
          return;
        }
        if (pointing.current === at.name) return;
        pointing.current = at.name;
        after(REST, () => setCard((now) => (now?.held === true ? now : { target, ...at, held: false })));
      },
      written: () => {
        clearTimeout(timer.current);
        pointing.current = null;
        setCard((now) => (now === null || now.held ? now : null));
      },
      menu: (target, point) => {
        const selected = target.selected();
        if (selected === null && target.variable(point) === null) return false;
        last.current = target;
        clearTimeout(timer.current);
        setCard(null);
        setMenu({ ...point, target });
        return true;
      },
    }),
    [after, leave],
  );

  const items = (): readonly MenuItem[] => {
    if (menu === null) return [];
    const { target } = menu;
    const { element } = target;
    const selected = target.selected();
    const at = target.variable(menu);
    // Once the menu has gone and given the focus back: what is done here may move it.
    const then = (act: () => void) => () => void requestAnimationFrame(act);
    const own: MenuItem[] = [];
    if (at !== null) own.push({ id: "show", label: t("variables.see", { name: at.name }), onSelect: then(() => show(target, at)) });
    if (selected !== null) {
      const why = environment === null ? { detail: t("variables.noEnvironment") } : canMake(selected) ? {} : { detail: t("variables.hasVariables") };
      own.push({ id: "make", label: t("variables.make"), disabled: !canMake(selected), ...why, onSelect: then(() => onMake(selected)) });
    }
    const clipboard = (command: "cut" | "copy") => () => {
      element.focus();
      document.execCommand(command);
    };
    const paste = () => {
      // The system may ask the person first. With a no, nothing is written.
      void navigator.clipboard.readText().then(
        (text) => {
          if (text !== "" && element.isConnected) target.insert(text);
        },
        () => undefined,
      );
    };
    const usual: MenuItem[] = [];
    // The page cannot copy from a field that hides what it has.
    if (selected !== null && !selected.isSecret) usual.push({ id: "cut", label: t("variables.cut"), onSelect: clipboard("cut") }, { id: "copy", label: t("variables.copy"), onSelect: clipboard("copy") });
    // WebKitGTK gives a page nothing of the clipboard: there it is pasted with the keys.
    if (PLATFORM !== "linux") usual.push({ id: "paste", label: t("variables.paste"), onSelect: paste });
    return [...own, ...usual.map((item, place) => (place === 0 ? { ...item, separatorBefore: true } : item))];
  };

  return (
    <Actions.Provider value={actions}>
      <Known.Provider value={variables}>
        {children}
        {menu !== null && <Menu x={menu.x} y={menu.y} label={t("variables.menu")} items={items()} onClose={() => setMenu(null)} />}
        {card !== null && variables !== null && (
          <VariableCard
            key={card.name}
            card={card}
            variables={variables}
            onEnter={() => clearTimeout(timer.current)}
            onLeave={leave}
            onHold={() => setCard((now) => now && { ...now, held: true })}
            onEditEnvironment={onEditEnvironment}
            onChanged={onChanged}
            onCaptured={onCaptured}
            onClose={() => {
              pointing.current = null;
              setCard(null);
            }}
          />
        )}
      </Known.Provider>
    </Actions.Provider>
  );
}

/** What is being written in the card, over what the environment's file said. */
type Editing = { readonly says: EnvironmentSaysItem; readonly value: string };

/** What a variable is worth and where that comes from, beside it, with a way to change it. It takes
 *  the focus when it is asked for, and Escape gives it back. */
function VariableCard({
  card: { target, name, spot, held },
  variables: { environment, worth: all },
  onEnter,
  onLeave,
  onHold,
  onEditEnvironment,
  onChanged,
  onCaptured,
  onClose,
}: {
  card: Card;
  variables: Variables;
  onEnter: () => void;
  onLeave: () => void;
  onHold: () => void;
  onEditEnvironment: (id: string) => void;
  onChanged: () => Promise<void>;
  onCaptured: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const ref = useRef<HTMLDivElement>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const worth = all.get(name) ?? NONE;

  // Under the variable, or over it when there is no room.
  useLayoutEffect(() => {
    const card = ref.current;
    if (!card) return;
    const { width, height } = card.getBoundingClientRect();
    const below = spot.bottom + height <= window.innerHeight;
    card.style.left = `${Math.max(0, Math.min(spot.left, window.innerWidth - width))}px`;
    card.style.top = `${Math.max(0, below ? spot.bottom : spot.top - height)}px`;
  });

  const isEditing = editing !== null;
  useEffect(() => {
    if (held || isEditing) (ref.current?.querySelector<HTMLElement>("input, button") ?? ref.current)?.focus();
  }, [held, isEditing]);
  const close = () => {
    const hadFocus = ref.current?.contains(document.activeElement) === true;
    onClose();
    if (hadFocus && target.element.isConnected) target.element.focus();
  };
  const latest = useRef(close);
  latest.current = close;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      event.preventDefault();
      latest.current();
    };
    const outside = (event: Event) => {
      if (!ref.current?.contains(event.target as Node)) latest.current();
    };
    document.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("scroll", outside, true);
    window.addEventListener("resize", outside);
    return () => {
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("scroll", outside, true);
      window.removeEventListener("resize", outside);
    };
  }, []);

  const edit = async () => {
    if (environment === null || busy) return;
    onHold();
    // A secret, or what may be one, is changed where the environment is, and is not read here.
    if (worth.kind === "secret" || worth.kind === "hidden") {
      onClose();
      return onEditEnvironment(environment.id);
    }
    setBusy(true);
    const result = await commands.openEnvironment(environment.id);
    setBusy(false);
    if (result.status === "error") return setFailure(errorText(t, result.error));
    const now = result.data.variables[name];
    if (now?.kind === "secret") {
      onClose();
      return onEditEnvironment(environment.id);
    }
    setFailure(null);
    setEditing({ says: result.data, value: now?.value ?? "" });
  };
  const forget = async (captured: number) => {
    if (busy) return;
    setBusy(true);
    const result = await commands.forgetCaptured(environment?.id ?? null, captured);
    setBusy(false);
    if (result.status === "error") return setFailure(errorText(t, result.error));
    onCaptured();
    close();
  };
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (environment === null || editing === null || busy) return;
    const { says, value } = editing;
    setBusy(true);
    const result = await commands.saveEnvironment(environment.id, says, { ...says, variables: { ...says.variables, [name]: { kind: "text", value } } }, [], []);
    await onChanged();
    setBusy(false);
    if (result.status === "error") return setFailure(errorText(t, result.error));
    close();
  };

  return (
    <div
      ref={ref}
      className="variable-card"
      role="dialog"
      aria-label={t("variables.card", { name })}
      aria-describedby={`${id}-worth ${id}-from`}
      tabIndex={-1}
      onMouseEnter={onEnter}
      onMouseLeave={onLeave}
      onBlur={(event) => {
        if (event.relatedTarget !== null && !event.currentTarget.contains(event.relatedTarget)) onClose();
      }}
    >
      <p className="variable-card-name">{name}</p>
      <p id={`${id}-worth`} className="variable-card-worth">
        <WorthText worth={worth} />
      </p>
      <p id={`${id}-from`} className="field-help">
        {worth.kind === "captured" ? t("variables.captured") : environment === null ? t("variables.noEnvironment") : environment.team === null ? t("variables.from", { environment: environment.name }) : t("variables.fromTeam", { environment: environment.name, team: environment.team })}
      </p>
      {editing !== null && environment !== null ? (
        <form className="variable-card-form" onSubmit={(event) => void save(event)}>
          <input
            type="text"
            className="input input-code"
            aria-label={t("variables.newValue", { name })}
            aria-describedby={environment.team === null ? undefined : `${id}-team`}
            spellCheck={false}
            autoComplete="off"
            value={editing.value}
            onChange={(event) => setEditing({ ...editing, value: event.target.value })}
          />
          {environment.team !== null && (
            <p id={`${id}-team`} className="field-help">
              {t("variables.inTeam", { team: environment.team })}
            </p>
          )}
          <div className="variable-card-actions">
            <button type="button" className="button" onClick={close}>
              {t("dialog.cancel")}
            </button>
            <button type="submit" className="button button-primary" disabled={busy}>
              {t("environment.save")}
            </button>
          </div>
        </form>
      ) : worth.kind === "captured" || worth.kind === "notCaptured" ? (
        // It is worth more than what the environment says: nothing would change by writing there.
        <div className="variable-card-actions">
          <button type="button" className="button" onClick={() => void forget(worth.id)}>
            {t("variables.forget")}
          </button>
        </div>
      ) : (
        environment !== null && (
          <div className="variable-card-actions">
            <button type="button" className="button" onClick={() => void edit()}>
              {t(worth.kind === "secret" || worth.kind === "hidden" ? "variables.editEnvironment" : hasValue(worth) ? "variables.change" : "variables.give")}
            </button>
          </div>
        )
      )}
      {failure !== null && (
        <p className="field-error" role="alert">
          {failure}
        </p>
      )}
    </div>
  );
}
