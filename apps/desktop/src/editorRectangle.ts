// Shift+Alt and the mouse select a rectangle, as in VS Code: a drag, or two clicks. Copied from
// SpelaionDB's editor (`1057086c`, `apps/desktop/src/components/SqlEditor.tsx`).
import { countColumn, EditorSelection, type EditorState, findColumn } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

// Retain the previous modified click so two Shift+Alt clicks define a rectangle.
// A normal click (or moving/typing with the keyboard) starts a new gesture.
const rectangleAnchors = new WeakMap<EditorView, { pos: number; doc: EditorState["doc"] }>();
export const rectangleGesture = [
  EditorView.domEventObservers({
    mousedown: (event, view) => {
      if (!(event.button === 0 && event.shiftKey && event.altKey && !event.ctrlKey && !event.metaKey)) rectangleAnchors.delete(view);
    },
    keydown: (event, view) => {
      if (event.key !== "Alt" && event.key !== "Shift") rectangleAnchors.delete(view);
    },
  }),
  EditorView.mouseSelectionStyle.of((view, event) => {
    if (event.button !== 0 || !event.shiftKey || !event.altKey || event.ctrlKey || event.metaKey) return null;
    const clicked = view.posAtCoords({ x: event.clientX, y: event.clientY });
    if (clicked === null) return null;
    const previous = rectangleAnchors.get(view);
    let clickAnchor = previous?.doc === view.state.doc ? previous.pos : view.state.selection.main.head;
    let dragAnchor = clicked;
    rectangleAnchors.set(view, { pos: clicked, doc: view.state.doc });
    return {
      get(current) {
        const dragging = Math.abs(current.clientX - event.clientX) > 2 || Math.abs(current.clientY - event.clientY) > 2;
        if (dragging) rectangleAnchors.delete(view);
        const end = view.posAtCoords({ x: current.clientX, y: current.clientY }, false);
        if (end === null) return view.state.selection;
        const state = view.state;
        const start = dragging ? dragAnchor : clickAnchor;
        const first = state.doc.lineAt(start);
        const last = state.doc.lineAt(end);
        const startColumn = countColumn(first.text, state.tabSize, start - first.from);
        const endColumn = countColumn(last.text, state.tabSize, end - last.from);
        const ranges = [];
        const low = Math.min(first.number, last.number);
        const high = Math.max(first.number, last.number);
        for (let number = low; number <= high; number++) {
          const line = state.doc.line(number);
          const from = line.from + findColumn(line.text, Math.min(startColumn, endColumn), state.tabSize);
          const to = line.from + findColumn(line.text, Math.max(startColumn, endColumn), state.tabSize);
          ranges.push(startColumn <= endColumn ? EditorSelection.range(from, to) : EditorSelection.range(to, from));
        }
        return EditorSelection.create(ranges, last.number - low);
      },
      update(update) {
        if (update.docChanged) {
          clickAnchor = update.changes.mapPos(clickAnchor);
          dragAnchor = update.changes.mapPos(dragAnchor);
          rectangleAnchors.delete(view);
        }
      },
    };
  }),
];
