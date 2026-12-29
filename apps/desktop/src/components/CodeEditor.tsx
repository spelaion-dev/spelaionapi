import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentLess, indentMore } from "@codemirror/commands";
import { json } from "@codemirror/lang-json";
import { xml } from "@codemirror/lang-xml";
import { bracketMatching, foldGutter, foldKeymap, HighlightStyle, indentOnInput, indentUnit, syntaxHighlighting } from "@codemirror/language";
import { closeSearchPanel, highlightSelectionMatches, openSearchPanel, searchKeymap, searchPanelOpen } from "@codemirror/search";
import { Compartment, EditorState, type Extension, Prec } from "@codemirror/state";
import {
  drawSelection,
  dropCursor,
  EditorView,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import type { TextKindItem } from "../bindings";
import { occurrenceOrigin, selectNextOccurrence } from "../editorOccurrences";
import { rectangleGesture } from "../editorRectangle";
import { type EditorBridge, editorVariables, variablesChanged } from "../editorVariables";
import { worthText } from "../environmentTexts";
import { useKnownVariables, useVariableActions } from "./Variables";

// SpelaionDB's editor (`1057086c`, `apps/desktop/src/components/SqlEditor.tsx`) without what is
// SQL's: its colors are tokens, so a change of theme never rebuilds the editor.

const TAB_SIZE = 2;

const theme = EditorView.theme({
  "&": { height: "100%", fontSize: "var(--editor-font-size)", backgroundColor: "var(--editor-bg)", color: "var(--fg)" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--font-code)", lineHeight: "var(--leading-prose)" },
  ".cm-gutters": { backgroundColor: "var(--editor-bg)", color: "var(--muted)", border: "none" },
  ".cm-content": { caretColor: "var(--accent)" },
  ".cm-selectionMatch": { backgroundColor: "var(--accent-soft)" },
  ".cm-selectionMatch-main": { backgroundColor: "transparent" },
  ".cm-activeLine, .cm-activeLineGutter": { backgroundColor: "var(--editor-active)" },
  "&.cm-focused .cm-cursor": { borderLeftColor: "var(--accent)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground, .cm-content ::selection": {
    backgroundColor: "var(--accent-soft)",
  },
  ".cm-foldPlaceholder": { backgroundColor: "var(--bg)", borderColor: "var(--line-strong)", color: "var(--muted)" },
  ".cm-panels": { backgroundColor: "var(--panel)", color: "var(--fg)" },
  ".cm-panels.cm-panels-bottom": { borderTop: "var(--hairline) solid var(--line)" },
  // The list of what completes a name, as SpelaionDB's.
  ".cm-tooltip.cm-tooltip-autocomplete": { border: "var(--hairline) solid var(--line)", borderRadius: "var(--radius-md)", backgroundColor: "var(--panel)", color: "var(--fg)", boxShadow: "var(--shadow-popover)", overflow: "hidden" },
  ".cm-tooltip.cm-tooltip-autocomplete > ul": { maxWidth: "var(--completions-max-w)", maxHeight: "var(--completions-max-h)", fontFamily: "var(--font-code)", fontSize: "var(--text-md)" },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li": { display: "flex", alignItems: "center", gap: "var(--space-lg)", minHeight: "var(--row-h)", padding: "0 var(--space-md)" },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li[aria-selected]": { backgroundColor: "var(--accent-soft)", color: "var(--fg)" },
  ".cm-completionLabel": { flex: "none" },
  ".cm-completionMatchedText": { textDecoration: "none", fontWeight: "600" },
  ".cm-completionDetail": { overflow: "hidden", marginInlineStart: "auto", color: "var(--muted)", fontFamily: "var(--font-ui)", fontSize: "var(--text-sm)", fontStyle: "normal", textOverflow: "ellipsis", whiteSpace: "nowrap" },
  ".cm-tooltip-autocomplete > ul > li[aria-selected] .cm-completionDetail": { color: "var(--fg)" },
  ".cm-searchMatch": { backgroundColor: "var(--warning-soft)" },
  ".cm-searchMatch-selected": { backgroundColor: "var(--accent-soft)" },
  ".cm-panel.cm-search": { padding: "var(--space-md)", fontFamily: "var(--font-ui)", fontSize: "var(--text-md)" },
  ".cm-panel.cm-search label": { fontSize: "var(--text-md)" },
  ".cm-panel.cm-search input[type=checkbox]": { accentColor: "var(--accent)", verticalAlign: "middle" },
  ".cm-textfield, .cm-button": {
    height: "var(--control-md)",
    padding: "0 var(--space-md)",
    border: "var(--hairline) solid var(--line-strong)",
    borderRadius: "var(--radius-md)",
    backgroundImage: "none",
    backgroundColor: "var(--panel)",
    color: "var(--fg)",
    fontFamily: "var(--font-ui)",
    fontSize: "var(--text-md)",
    verticalAlign: "middle",
  },
  ".cm-button:hover": { backgroundColor: "var(--hover)" },
  ".cm-panel.cm-search :is(input, button):focus-visible": { outline: "var(--focus-ring) solid var(--accent)", outlineOffset: "var(--hairline)" },
  ".cm-panel.cm-search [name=close]": { color: "var(--muted)", fontSize: "var(--text-lg)" },
});

const colors = HighlightStyle.define([
  { tag: [tags.propertyName, tags.tagName], class: "code-name" },
  { tag: [tags.string, tags.attributeValue], class: "code-string" },
  { tag: [tags.number, tags.bool, tags.null, tags.attributeName], class: "code-literal" },
]);

/** Ctrl+Enter sends the request: the editor does not write a line with it. */
const writingKeys = defaultKeymap.filter((binding) => binding.key !== "Mod-Enter");

const setup: Extension = [
  highlightActiveLineGutter(),
  highlightSpecialChars(),
  history(),
  foldGutter(),
  drawSelection(),
  dropCursor(),
  EditorState.allowMultipleSelections.of(true),
  indentOnInput(),
  bracketMatching(),
  closeBrackets(),
  rectangleGesture,
  occurrenceOrigin,
  EditorView.clickAddsSelectionRange.of((event) => (event.altKey && !event.shiftKey) || event.ctrlKey || event.metaKey),
  highlightActiveLine(),
  highlightSelectionMatches({ highlightWordAroundCursor: true }),
  Prec.highest(
    keymap.of([
      { key: "Mod-d", run: selectNextOccurrence },
      { key: "Tab", run: indentMore, shift: indentLess },
    ]),
  ),
  keymap.of([...closeBracketsKeymap, ...writingKeys, ...searchKeymap, ...historyKeymap, ...foldKeymap]),
  EditorState.tabSize.of(TAB_SIZE),
  indentUnit.of(" ".repeat(TAB_SIZE)),
  syntaxHighlighting(colors),
  theme,
];

export type EditorPreferences = { readonly fontSize: number; readonly lineNumbers: boolean; readonly wordWrap: boolean };

function preferred(preferences: EditorPreferences): Extension {
  return [
    preferences.lineNumbers ? lineNumbers() : [],
    preferences.wordWrap ? EditorView.lineWrapping : [],
    EditorView.theme({ "&": { "--editor-font-size": `${preferences.fontSize}px` } }),
  ];
}

function languageOf(kind: TextKindItem): Extension {
  switch (kind) {
    case "json":
      return json();
    case "xml":
      return xml();
    case "text":
      return [];
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** The app's code editor, CodeMirror's, for a request's body. `initial` is its text when
 *  it opens; from then on the text is the editor's, told by `onChange`. */
export function CodeEditor({
  label,
  language,
  takesVariables,
  initial,
  preferences,
  onChange,
}: {
  /** Its accessible name. */
  label: string;
  language: TextKindItem;
  /** Whether a `{{name}}` in it is a variable. */
  takesVariables: boolean;
  initial: string;
  preferences: EditorPreferences;
  onChange: (text: string) => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const settings = useRef(new Compartment());
  const texts = useRef(new Compartment());
  const written = useRef(new Compartment());
  const change = useRef(onChange);
  change.current = onChange;
  const variables = useKnownVariables();
  const actions = useVariableActions();
  const taken = useRef(new Compartment());
  const bridge = useRef<EditorBridge>({ ...actions, variables, worthText: (worth) => worthText(t, worth) });
  bridge.current = { ...actions, variables, worthText: (worth) => worthText(t, worth) };
  const withVariables = (): Extension => (takesVariables ? editorVariables(bridge) : []);

  // CodeMirror's own texts (its search, its folds) are the app's too.
  const spoken = (): Extension => [
    EditorState.phrases.of(t("codeMirror", { returnObjects: true }) as Record<string, string>),
    EditorView.contentAttributes.of({ "aria-label": label }),
  ];
  const { fontSize, lineNumbers: numbers, wordWrap } = preferences;

  useEffect(() => {
    if (!host.current) return;
    const editor = new EditorView({
      parent: host.current,
      state: EditorState.create({
        doc: initial,
        extensions: [
          settings.current.of(preferred(preferences)),
          texts.current.of(spoken()),
          written.current.of(languageOf(language)),
          taken.current.of(withVariables()),
          setup,
          EditorView.updateListener.of((update) => {
            if (update.docChanged) change.current(update.state.doc.toString());
          }),
        ],
      }),
    });
    view.current = editor;
    return () => {
      editor.destroy();
      view.current = null;
    };
    // Once: what changes later is given to the open editor below, which keeps its text and undo.
  }, []);

  useEffect(() => {
    view.current?.dispatch({ effects: settings.current.reconfigure(preferred({ fontSize, lineNumbers: numbers, wordWrap })) });
  }, [fontSize, numbers, wordWrap]);

  useEffect(() => {
    view.current?.dispatch({ effects: written.current.reconfigure(languageOf(language)) });
  }, [language]);

  useEffect(() => {
    view.current?.dispatch({ effects: taken.current.reconfigure(withVariables()) });
  }, [takesVariables, i18n.language]);

  useEffect(() => {
    view.current?.dispatch({ effects: variablesChanged.of(null) });
  }, [variables]);

  useEffect(() => {
    const editor = view.current;
    if (!editor) return;
    editor.dispatch({ effects: texts.current.reconfigure(spoken()) });
    // An open search panel keeps the texts it was drawn with: it is drawn again.
    if (searchPanelOpen(editor.state)) {
      closeSearchPanel(editor);
      openSearchPanel(editor);
    }
  }, [i18n.language, label]);

  return <div ref={host} className="code-editor" />;
}
