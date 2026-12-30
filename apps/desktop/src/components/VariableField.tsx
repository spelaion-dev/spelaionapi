import { type InputHTMLAttributes, type KeyboardEvent, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { worthText } from "../environmentTexts";
import { hasValue } from "../useVariables";
import type { FieldTarget } from "../variableTarget";
import { isMadeUp, MOST, matching, nameOf, offered, pieces, startedAt, type Piece, variableAt, variablesIn } from "../variables";
import { useKnownVariables, useMadeUp, useVariableActions } from "./Variables";

/** What a list offers, and what it writes from `from` to `to`. */
type Offer = {
  readonly from: number;
  readonly to: number;
  readonly options: readonly { readonly label: string; readonly detail: string | null; readonly text: string }[];
  /** With those that are not shown. */
  readonly total: number;
};

const NO_SUGGESTIONS: readonly string[] = [];

type Props = Omit<InputHTMLAttributes<HTMLInputElement>, "onChange" | "value" | "className" | "type"> & {
  readonly className: string;
  readonly value: string;
  readonly type?: "text" | "password";
  /** What it is, for the name of a variable that is made of what is selected. */
  readonly called?: string;
  /** Whether a `{{name}}` in it is a variable. */
  readonly takesVariables?: boolean;
  /** What it usually says. */
  readonly suggestions?: readonly string[];
  /** Whether it hides what is typed: all of it can be made a variable, selected or not. */
  readonly isSecret?: boolean;
  /** What a text that is selected in it says, when it is written in another way there. */
  readonly read?: (text: string) => string;
  readonly onChange: (value: string) => void;
};

/** A field of one line that takes variables: `{{` offers the ones that there are, each is coloured
 *  by whether it has a value, and the pointer or a command shows what it is worth. It can also
 *  offer what it usually says. The list is moved through as the editor's: the arrows, Enter or Tab
 *  to take one, Escape to close it and Ctrl+Space to ask for it.
 *
 *  It is the browser's own field. What is coloured is drawn over it, letter over letter, and only
 *  while it has a variable. */
export function VariableField({ className, value, type = "text", called = "", takesVariables = true, suggestions = NO_SUGGESTIONS, isSecret = false, read, onChange, onKeyDown, ...rest }: Props) {
  const { t } = useTranslation("shell");
  const id = useId();
  const input = useRef<HTMLInputElement>(null);
  const shown = useRef<HTMLSpanElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const variables = useKnownVariables();
  const madeUp = useMadeUp();
  const actions = useVariableActions();
  /** The list that is open: where the cursor was, and what is selected. */
  const [open, setOpen] = useState<{ readonly caret: number; readonly selected: number } | null>(null);

  const offers = takesVariables || suggestions.length > 0;
  const isColoured = takesVariables && type === "text" && value.includes("{{");
  const found = useMemo(() => (isColoured ? variablesIn(value) : []), [isColoured, value]);
  /** Whether a piece is a variable with no value, or what nothing makes up. */
  const isWithout = (piece: Piece) => {
    const name = nameOf(value, piece);
    if (piece.kind === "made") return madeUp.length > 0 && !isMadeUp(name, madeUp);
    return piece.kind === "variable" && variables !== null && !hasValue(variables.worth.get(name));
  };
  const drawn = isColoured ? pieces(value) : [];
  const without = [...new Set(drawn.filter(isWithout).map((piece) => nameOf(value, piece)))];

  const offerAt = (text: string, caret: number): Offer | null => {
    const started = takesVariables ? startedAt(text.slice(0, caret), text.slice(caret)) : null;
    if (started !== null) {
      const all = matching(offered(started.typed, variables?.all ?? [], madeUp), started.typed, ({ name }) => name);
      const options = all.slice(0, MOST).map((one) => ({ label: one.name, detail: "example" in one ? one.example : worthText(t, one.worth), text: `${one.name}}}` }));
      return options.length === 0 ? null : { from: started.from, to: started.to, options, total: all.length };
    }
    if (caret !== text.length) return null;
    const usual = suggestions.filter((one) => one.toLowerCase().startsWith(text.toLowerCase()));
    if (usual.length === 0 || (usual.length === 1 && usual[0] === text)) return null;
    return { from: 0, to: text.length, options: usual.slice(0, MOST).map((one) => ({ label: one, detail: null, text: one })), total: usual.length };
  };
  const offer = open === null ? null : offerAt(value, open.caret);
  const isOpen = offer !== null;
  const selected = Math.min(open?.selected ?? 0, (offer?.options.length ?? 1) - 1);
  const optionId = (at: number) => `${id}-option-${at}`;

  /** Where the letter `at` is drawn. */
  const spotOf = (at: number): DOMRect | null => {
    const field = input.current;
    if (field === null) return null;
    let left = at;
    const walker = shown.current === null ? null : document.createTreeWalker(shown.current, NodeFilter.SHOW_TEXT);
    for (let node = walker?.nextNode() ?? null; node !== null; node = walker?.nextNode() ?? null) {
      const { length } = node.textContent ?? "";
      if (left <= length) {
        const range = document.createRange();
        range.setStart(node, left);
        range.collapse(true);
        const box = field.getBoundingClientRect();
        const letter = range.getBoundingClientRect();
        // As tall as the field, and never out of it.
        return new DOMRect(Math.max(box.left, Math.min(letter.left, box.right)), box.top, 0, box.height);
      }
      left -= length;
    }
    return field.getBoundingClientRect();
  };

  // The colours go with the text as the field scrolls it, which not every engine tells of.
  const follow = () => {
    if (shown.current !== null && input.current !== null) shown.current.style.transform = `translateX(${-input.current.scrollLeft}px)`;
  };
  useLayoutEffect(follow);

  const from = offer?.from;
  useLayoutEffect(() => {
    const box = list.current;
    const spot = from === undefined ? null : spotOf(from);
    if (box === null || spot === null) return;
    const { width, height } = box.getBoundingClientRect();
    const fits = spot.bottom + height <= window.innerHeight;
    box.style.left = `${Math.max(0, Math.min(spot.left, window.innerWidth - width))}px`;
    box.style.top = `${Math.max(0, fits ? spot.bottom : spot.top - height)}px`;
  });
  useEffect(() => {
    if (isOpen) document.getElementById(optionId(selected))?.scrollIntoView({ block: "nearest" });
  }, [isOpen, selected]);
  useEffect(() => {
    if (!isOpen) return;
    const close = (event: Event) => {
      if (event.target !== input.current && !list.current?.contains(event.target as Node)) setOpen(null);
    };
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [isOpen]);

  /** Writes `text` over a part of the field as if it was typed, so that it can be undone. */
  const write = (start: number, end: number, text: string) => {
    const field = input.current;
    if (field === null) return;
    field.focus();
    field.setSelectionRange(start, end);
    // Behind a dialog it takes no focus, and the command would write in what has it.
    if (document.activeElement === field && document.execCommand("insertText", false, text)) return;
    field.setRangeText(text, start, end, "end");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  };
  const take = (at: number) => {
    const option = offer?.options[at];
    if (offer === null || option === undefined) return;
    write(offer.from, offer.to, option.text);
    setOpen(null);
  };

  const latest = useRef({ value, called, spotOf, write, read, isColoured });
  latest.current = { value, called, spotOf, write, read, isColoured };
  const target = useMemo<FieldTarget | null>(() => {
    if (!takesVariables) return null;
    const range = () => ({ start: input.current?.selectionStart ?? 0, end: input.current?.selectionEnd ?? 0 });
    return {
      get element() {
        return input.current ?? document.body;
      },
      selected: () => {
        const { value, called, read } = latest.current;
        let { start, end } = range();
        if (start === end && isSecret) [start, end] = [0, value.length];
        if (start === end) return null;
        const text = value.slice(start, end);
        return { text: read?.(text) ?? text, called, isSecret, isThere: () => input.current?.value === value, replace: (text) => latest.current.write(start, end, text) };
      },
      variable: (point) => {
        const { value, isColoured, spotOf } = latest.current;
        if (!isColoured) return null;
        const at = point === undefined ? null : pointedAt(shown.current, point.x, point.y);
        const one = at === null ? variableAt(value, range().start) : (variablesIn(value)[at] ?? null);
        const spot = one === null ? null : spotOf(one.from);
        return one === null || spot === null ? null : { name: one.name, spot };
      },
      insert: (text) => {
        const { start, end } = range();
        latest.current.write(start, end, text);
      },
    };
  }, [takesVariables, isSecret]);

  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (!event.nativeEvent.isComposing) {
      const asks = (event.key === " " && event.ctrlKey) || (event.key === "ArrowDown" && !isOpen && (event.altKey || suggestions.length > 0));
      if (asks && !isOpen) {
        const caret = event.currentTarget.selectionStart ?? value.length;
        if (event.key === " " || offerAt(value, caret) !== null) event.preventDefault();
        setOpen({ caret, selected: 0 });
        return;
      }
      if (offer !== null) {
        const { length } = offer.options;
        const move = (to: number) => {
          event.preventDefault();
          setOpen((now) => now && { ...now, selected: to });
        };
        if (event.key === "ArrowDown") return move((selected + 1) % length);
        if (event.key === "ArrowUp") return move((selected - 1 + length) % length);
        if (event.key === "PageDown") return move(Math.min(selected + PAGE, length - 1));
        if (event.key === "PageUp") return move(Math.max(selected - PAGE, 0));
        if (event.key === "Escape") {
          event.preventDefault();
          return setOpen(null);
        }
        // With another key it is a command. What is already written leaves the key to the field.
        const isPlain = !event.ctrlKey && !event.metaKey && !event.altKey && !event.shiftKey;
        if (isPlain && (event.key === "Enter" || event.key === "Tab")) {
          if (offer.options[selected]?.text !== value) {
            event.preventDefault();
            return take(selected);
          }
          setOpen(null);
        }
      }
    }
    onKeyDown?.(event);
  };

  const describedBy = [rest["aria-describedby"], without.length > 0 ? `${id}-without` : undefined].filter((one) => one !== undefined).join(" ");
  const placeOf = new Map(found.map(({ from }, at) => [from, at]));
  return (
    <span className="variable-field">
      <input
        {...rest}
        ref={input}
        type={type}
        className={isColoured ? `${className} variable-field-under` : className}
        {...(offers ? { role: "combobox", "aria-autocomplete": "list", "aria-expanded": isOpen } : {})}
        aria-controls={isOpen ? `${id}-list` : undefined}
        aria-activedescendant={isOpen ? optionId(selected) : undefined}
        aria-describedby={describedBy === "" ? undefined : describedBy}
        spellCheck={false}
        autoComplete="off"
        value={value}
        onChange={(event) => {
          const field = event.target;
          actions.written();
          onChange(field.value);
          // What was taken away does not open a list: only what is written does.
          const caret = field.selectionStart ?? field.value.length;
          const { inputType } = event.nativeEvent as Partial<InputEvent>;
          const isWriting = inputType === "insertText" || inputType === "insertCompositionText" || open !== null;
          setOpen(isWriting && field.value !== "" ? { caret, selected: 0 } : null);
        }}
        onKeyDown={onKey}
        onFocus={(event) => {
          if (target !== null) actions.focused(target);
          rest.onFocus?.(event);
        }}
        onBlur={(event) => {
          setOpen(null);
          follow();
          rest.onBlur?.(event);
        }}
        onSelect={(event) => {
          follow();
          const caret = event.currentTarget.selectionStart ?? 0;
          setOpen((now) => (now === null || now.caret === caret ? now : null));
        }}
        onScroll={follow}
        onMouseMove={(event) => {
          if (target === null || !isColoured) return;
          const at = event.buttons === 0 ? pointedAt(shown.current, event.clientX, event.clientY) : null;
          const one = at === null ? undefined : found[at];
          const spot = one === undefined ? null : spotOf(one.from);
          actions.pointed(target, one === undefined || spot === null ? null : { name: one.name, spot });
        }}
        onMouseLeave={() => {
          if (target !== null) actions.pointed(target, null);
        }}
        onContextMenu={(event) => {
          if (target !== null && actions.menu(target, { x: event.clientX, y: event.clientY })) event.preventDefault();
        }}
      />
      {isColoured && (
        <span className={`${className} variable-field-over`} aria-hidden="true">
          <span className="variable-field-clip">
            <span ref={shown} className="variable-field-text">
              {drawn.map((piece) => {
                const text = value.slice(piece.from, piece.to);
                if (piece.kind === "text" || piece.kind === "mistyped") return <span key={piece.from}>{text}</span>;
                return (
                  <span key={piece.from} data-variable={placeOf.get(piece.from)} className={isWithout(piece) ? "code-variable code-variable-without" : "code-variable"}>
                    {text}
                  </span>
                );
              })}
            </span>
          </span>
        </span>
      )}
      {without.length > 0 && (
        <span id={`${id}-without`} className="visually-hidden">
          {t("variables.without", { names: without.join(", ") })}
        </span>
      )}
      {offer !== null &&
        createPortal(
          // A press on it leaves the focus in the field.
          <div ref={list} className="completions" onMouseDown={(event) => event.preventDefault()}>
            <ul id={`${id}-list`} className="completions-list" role="listbox" aria-label={t("codeMirror.Completions")}>
              {offer.options.map(({ label, detail }, at) => (
                <li key={label} id={optionId(at)} role="option" aria-selected={at === selected} className="completion" onClick={() => take(at)}>
                  <span className="completion-name">{label}</span>
                  {detail !== null && <span className="completion-detail">{detail}</span>}
                </li>
              ))}
            </ul>
            {offer.total > offer.options.length && <p className="completions-more">{t("finder.first", { shown: offer.options.length, total: offer.total })}</p>}
          </div>,
          document.body,
        )}
    </span>
  );
}

/** How many lines Page Up and Page Down move. */
const PAGE = 8;

/** Which of the variables that are drawn in `shown` has the point inside. */
function pointedAt(shown: Element | null, x: number, y: number): number | null {
  for (const one of shown?.querySelectorAll<HTMLElement>("[data-variable]") ?? []) {
    const box = one.getBoundingClientRect();
    if (x >= box.left && x <= box.right && y >= box.top && y <= box.bottom) return Number(one.dataset.variable);
  }
  return null;
}
