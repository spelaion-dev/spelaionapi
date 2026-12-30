// The variables of a body in the code editor: `{{` offers the ones that there are, each is coloured
// by whether it has a value, and the pointer, a menu or a command shows what it is worth. The same
// as `VariableField` does in a field of one line.
import { acceptCompletion, autocompletion, type Completion, type CompletionContext, type CompletionResult, closeCompletion, completionStatus, pickedCompletion } from "@codemirror/autocomplete";
import { type Extension, Prec, StateEffect } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import type { MadeUpItem } from "./bindings";
import { hasValue, type Variables, type Worth } from "./useVariables";
import type { FieldTarget, Spot } from "./variableTarget";
import { isMadeUp, MOST, nameOf, offered, pieces, startedAt, variableAt } from "./variables";

/** What the editor asks of the page, read each time: none of it makes the editor again. */
export type EditorBridge = {
  readonly variables: Variables | null;
  /** What can be made up when it is sent; none while it is not known. */
  readonly madeUp: readonly MadeUpItem[];
  readonly worthText: (worth: Worth) => string;
  readonly focused: (target: FieldTarget) => void;
  readonly pointed: (target: FieldTarget, at: { readonly name: string; readonly spot: Spot } | null) => void;
  readonly written: () => void;
  readonly menu: (target: FieldTarget, point: { readonly x: number; readonly y: number }) => boolean;
};

/** What the variables are worth has changed: they are coloured again. */
export const variablesChanged = StateEffect.define<null>();

/** The longest name that is looked for around a place: a body can be one line of a megabyte. */
const AROUND = 256;

const WITH_VALUE = Decoration.mark({ class: "code-variable" });
const WITHOUT = Decoration.mark({ class: "code-variable code-variable-without" });

/** Those in sight, a little more at each side so that none is cut. */
function coloured(view: EditorView, { variables, madeUp }: EditorBridge): DecorationSet {
  const marks = [];
  let done = 0;
  for (const { from, to } of view.visibleRanges) {
    const start = Math.max(done, from - AROUND);
    const text = view.state.sliceDoc(start, Math.min(view.state.doc.length, to + AROUND));
    for (const one of pieces(text)) {
      if (one.kind === "text" || one.kind === "mistyped") continue;
      const name = nameOf(text, one);
      const isKnown = one.kind === "made" ? madeUp.length === 0 || isMadeUp(name, madeUp) : variables === null || hasValue(variables.worth.get(name));
      marks.push((isKnown ? WITH_VALUE : WITHOUT).range(start + one.from, start + one.to));
      done = start + one.to;
    }
  }
  return Decoration.set(marks);
}

/** The variable that has the place `at` inside it or at one of its ends. */
function found(view: EditorView, at: number): { readonly name: string; readonly from: number; readonly to: number } | null {
  const start = Math.max(0, at - AROUND);
  const one = variableAt(view.state.sliceDoc(start, Math.min(view.state.doc.length, at + AROUND)), at - start);
  return one && { name: one.name, from: start + one.from, to: start + one.to };
}

/** The variable `one` and where it is drawn; `null` when it is out of sight. */
function placed(view: EditorView, one: ReturnType<typeof found>): { readonly name: string; readonly spot: Spot } | null {
  const spot = one && view.coordsAtPos(one.from, 1);
  return one && spot && { name: one.name, spot };
}

/** The one that is drawn at a point of the window. */
function pointed(view: EditorView, x: number, y: number): ReturnType<typeof found> {
  const at = view.posAtCoords({ x, y });
  const one = at === null ? null : found(view, at);
  if (one === null) return null;
  // The nearest letter can be far: past the end of its line, for one.
  const [start, end] = [view.coordsAtPos(one.from, 1), view.coordsAtPos(one.to, -1)];
  const isIn = start !== null && end !== null && y >= start.top && y <= end.bottom && (start.top !== end.top || (x >= start.left && x <= end.right));
  return isIn ? one : null;
}

/** The editor, as the menu and the commands see a field. */
export function targetOf(view: EditorView): FieldTarget {
  const insert = (text: string, from: number, to: number, userEvent: string) => {
    view.focus();
    view.dispatch({ changes: { from, to, insert: text }, selection: { anchor: from + view.state.toText(text).length }, scrollIntoView: true, userEvent });
  };
  return {
    element: view.contentDOM,
    selected: () => {
      const { from, to, empty } = view.state.selection.main;
      if (empty) return null;
      const { doc } = view.state;
      return { text: view.state.sliceDoc(from, to), called: "", isSecret: false, isThere: () => view.dom.isConnected && view.state.doc.eq(doc), replace: (text) => insert(text, from, to, "input") };
    },
    variable: (point) => placed(view, point === undefined ? found(view, view.state.selection.main.head) : pointed(view, point.x, point.y)),
    insert: (text) => {
      const { from, to } = view.state.selection.main;
      insert(text, from, to, "input.paste");
    },
  };
}

function completions(bridge: { readonly current: EditorBridge }) {
  /** Made again only when the variables are others: a list of a thousand is asked for at each letter. */
  let made: { readonly of: Variables | null; readonly madeUp: readonly MadeUpItem[]; readonly variables: readonly Completion[]; readonly values: readonly Completion[] } | null = null;
  const apply = (view: EditorView, option: Completion, from: number) => {
    const { head } = view.state.selection.main;
    const started = startedAt(view.state.sliceDoc(Math.max(0, head - AROUND), head), view.state.sliceDoc(head, head + AROUND));
    const to = started === null ? head : head + started.to - Math.min(head, AROUND);
    const insert = `${option.label}}}`;
    view.dispatch({ changes: { from, to, insert }, selection: { anchor: from + insert.length }, scrollIntoView: true, userEvent: "input.complete", annotations: pickedCompletion.of(option) });
  };
  return (context: CompletionContext): CompletionResult | null => {
    const { variables, madeUp, worthText } = bridge.current;
    const before = context.matchBefore(/\{\{(\$[\w.:+-]*|[\w.-]*)/);
    if (before === null) return null;
    if (made === null || made.of !== variables || made.madeUp !== madeUp) {
      made = {
        of: variables,
        madeUp,
        variables: (variables?.all ?? []).map(({ name, worth }) => ({ label: name, detail: worthText(worth), apply })),
        // After the variables, whatever their names.
        values: madeUp.map(({ name, example }) => ({ label: name, detail: example, apply, boost: -1 })),
      };
    }
    const typed = before.text.slice(2);
    const options = offered(typed, made.variables, made.values);
    if (options.length === 0) return null;
    // With the first letter what is offered is another list.
    return { from: before.from + 2, options, validFor: typed === "" ? /^$/ : typed.startsWith("$") ? /^\$[\w.:+-]*$/ : /^[\w.-]+$/ };
  };
}

/** Everything that the variables of a body need. */
export function editorVariables(bridge: { readonly current: EditorBridge }): Extension {
  const targets = new WeakMap<EditorView, FieldTarget>();
  const target = (view: EditorView) => {
    const known = targets.get(view) ?? targetOf(view);
    targets.set(view, known);
    return known;
  };
  const colours = ViewPlugin.define(
    (view) => ({
      marks: coloured(view, bridge.current),
      update(update: ViewUpdate) {
        const isAsked = update.transactions.some((one) => one.effects.some((effect) => effect.is(variablesChanged)));
        if (update.docChanged || update.viewportChanged || isAsked) this.marks = coloured(update.view, bridge.current);
        if (update.docChanged) bridge.current.written();
        // One that arrives after the editor lost the focus would stay open over what took it.
        if (!update.view.hasFocus && completionStatus(update.state) !== null) {
          setTimeout(() => {
            if (!update.view.hasFocus) closeCompletion(update.view);
          });
        }
      },
    }),
    { decorations: (plugin) => plugin.marks },
  );
  return [
    colours,
    autocompletion({ override: [completions(bridge)], icons: false, maxRenderedOptions: MOST }),
    // Before the ones that indent. Enter, the arrows and Escape are CodeMirror's own.
    Prec.highest(keymap.of([{ key: "Tab", run: acceptCompletion }])),
    EditorView.domEventHandlers({
      focus: (_event, view) => {
        bridge.current.focused(target(view));
        return false;
      },
      blur: (_event, view) => {
        setTimeout(() => {
          if (!view.hasFocus) closeCompletion(view);
        });
        return false;
      },
      mousemove: (event, view) => {
        bridge.current.pointed(target(view), event.buttons === 0 ? placed(view, pointed(view, event.clientX, event.clientY)) : null);
        return false;
      },
      mouseleave: (_event, view) => {
        bridge.current.pointed(target(view), null);
        return false;
      },
      contextmenu: (event, view) => {
        if (!bridge.current.menu(target(view), { x: event.clientX, y: event.clientY })) return false;
        event.preventDefault();
        return true;
      },
    }),
  ];
}
