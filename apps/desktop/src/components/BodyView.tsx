import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type AnswerItem, commands, type CommandError_Serialize as CommandError, type FoundItem, type SearchStartItem } from "../bindings";
import { BodyViewer } from "../bodyViewer";
import { errorText } from "../errorText";
import { Icon } from "./Icons";

/** How long a search takes before it is said that it goes on. */
const SAID_AFTER_MS = 300;

type Outcome = { readonly kind: "none" } | { readonly kind: "searching" } | { readonly kind: "notFound" } | { readonly kind: "failed"; readonly error: CommandError };
const NONE: Outcome = { kind: "none" };

/** An answer's body and the search in it. The body is not here: `BodyViewer` draws the rows in
 *  sight, which the core reads. */
export function BodyView({ send, answer, fontSize }: { send: number; answer: AnswerItem; fontSize: number }) {
  const { t } = useTranslation("shell");
  const host = useRef<HTMLDivElement>(null);
  const viewer = useRef<BodyViewer | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const [outcome, setOutcome] = useState<Outcome>(NONE);
  const [unread, setUnread] = useState<CommandError | null>(null);
  const found = useRef<FoundItem | null>(null);
  const searching = useRef(false);
  const written = useRef(text);
  written.current = text;

  useEffect(() => {
    if (!host.current) return;
    const drawn = new BodyViewer(host.current, answer.rows, fontSize, async (first, count) => {
      const result = await commands.readBody(send, { first, count });
      if (result.status === "ok") return result.data;
      // The viewer goes with its answer: only a body that is still here failed.
      if (viewer.current === drawn) setUnread(result.error);
      return null;
    });
    viewer.current = drawn;
    return () => {
      viewer.current = null;
      drawn.destroy();
    };
    // The size of its letters is given to the open viewer below, which keeps its place.
  }, [send, answer.rows]);
  useEffect(() => viewer.current?.setFontSize(fontSize), [fontSize]);

  const mark = (match: FoundItem | null) => {
    found.current = match;
    viewer.current?.show(match);
  };
  const find = async (forwards: boolean) => {
    if (text === "" || searching.current) return;
    searching.current = true;
    const saying = setTimeout(() => setOutcome({ kind: "searching" }), SAID_AFTER_MS);
    const last = found.current;
    const start: SearchStartItem = forwards
      ? last === null
        ? { kind: "top" }
        : { kind: "after", offset: last.offset }
      : { kind: "before", offset: last?.offset ?? answer.length };
    const result = await commands.findInBody(send, text, start);
    clearTimeout(saying);
    searching.current = false;
    if (written.current !== text) setOutcome(NONE);
    else if (result.status === "error") setOutcome({ kind: "failed", error: result.error });
    else {
      setOutcome(result.data === null ? { kind: "notFound" } : NONE);
      mark(result.data);
    }
  };
  const onFieldKey = (event: KeyboardEvent<HTMLInputElement>) => {
    // An Enter that ends the writing of a character is not a search: WebKit tells it by its code.
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    void find(!event.shiftKey);
  };
  const onKey = (event: KeyboardEvent) => {
    if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.key.toLowerCase() !== "f") return;
    event.preventDefault();
    field.current?.focus();
    field.current?.select();
  };
  const said = (): string => {
    switch (outcome.kind) {
      case "none":
        return "";
      case "searching":
        return t("answer.searching");
      case "notFound":
        return t("answer.notFound");
      case "failed":
        return errorText(t, outcome.error);
      default: {
        const unknown: never = outcome;
        return unknown;
      }
    }
  };
  const previous = t("withShortcut", { label: t("answer.previous"), shortcut: "Shift+Enter" });
  const next = t("withShortcut", { label: t("answer.next"), shortcut: "Enter" });

  return (
    <div className="body-panel" onKeyDown={onKey}>
      <div className="body-search" role="search">
        <input
          ref={field}
          type="text"
          className="input body-search-field"
          aria-label={t("answer.search")}
          placeholder={t("answer.search")}
          spellCheck={false}
          autoComplete="off"
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            setOutcome(NONE);
            mark(null);
          }}
          onKeyDown={onFieldKey}
        />
        <button type="button" className="icon-button" aria-label={t("answer.previous")} title={previous} onClick={() => void find(false)}>
          <Icon name="previous" />
        </button>
        <button type="button" className="icon-button" aria-label={t("answer.next")} title={next} onClick={() => void find(true)}>
          <Icon name="next" />
        </button>
        <p className="body-search-outcome" role="status">
          {said()}
        </p>
      </div>
      {unread !== null && (
        <p className="answer-problem" role="alert">
          {errorText(t, unread)}
        </p>
      )}
      <div ref={host} className="body-view" role="region" aria-label={t("answer.body")} tabIndex={0} />
    </div>
  );
}
