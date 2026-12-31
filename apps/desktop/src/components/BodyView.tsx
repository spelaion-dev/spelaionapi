import { type KeyboardEvent, type ReactNode, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type AnswerItem, type BodyViewItem, commands, type CommandError_Serialize as CommandError, type FoundItem, type SearchStartItem, type SizeItem } from "../bindings";
import { BodyViewer } from "../bodyViewer";
import { useCodeFont } from "../codeFont";
import { errorText } from "../errorText";
import type { RecentPaths } from "../useRecentPaths";
import { DrawnBody, type DrawnHere, useOpenPage } from "./DrawnBody";
import { Icon } from "./Icons";
import { PathField, PathOfPlace, PathProblem, useFilter } from "./PathFilter";
import { Segmented } from "./Segmented";
import { TableView } from "./TableView";

/** How long something takes before it is said that it goes on. */
const SAID_AFTER_MS = 300;

type Outcome = { readonly kind: "none" } | { readonly kind: "searching" } | { readonly kind: "notFound" } | { readonly kind: "failed"; readonly error: CommandError };
const NONE: Outcome = { kind: "none" };

/** The body laid out to be read, which the core makes. */
type Formatted =
  | { readonly kind: "making"; readonly long: boolean }
  | { readonly kind: "made"; readonly size: SizeItem }
  | { readonly kind: "failed"; readonly error: CommandError };

/** What the person chose, whatever the answer is: `best` is the first one that it has. */
export type ShownAs = "best" | "raw" | "table" | "drawn" | "bytes";

type Shown = "raw" | "formatted" | "picture" | "table" | "drawn" | "bytes";

/** How many bytes the core gives in each row of them, and how many digits say where one starts. */
const BYTES_IN_ROW = 16;
const PLACE_DIGITS = 8;

/** How long a body of `length` bytes is, seen as them. */
export const sizeInBytes = (length: number): SizeItem => ({ rows: Math.ceil(length / BYTES_IN_ROW), length });

/** What of it is drawn in its panel. A page has a window of its own. */
const drawnHere = ({ drawing }: AnswerItem): DrawnHere | null => (drawing === "page" ? null : (drawing ?? null));

/** The ways to show an answer's body, the best one first. An SVG is text before it is drawn. */
function viewsOf(answer: AnswerItem): readonly [Shown, ...Shown[]] {
  const [best, ...others] = textViewsOf(answer);
  if (answer.drawing === "pdf" || answer.drawing === "sound" || answer.drawing === "video") return ["drawn", best, ...others, "bytes"];
  return [best, ...(drawnHere(answer) ? (["drawn"] as const) : []), ...others, "bytes"];
}

function textViewsOf({ look }: AnswerItem): readonly [Shown, ...Shown[]] {
  switch (look) {
    case "text":
      return ["raw"];
    case "json":
      return ["formatted", "table", "raw"];
    case "xml":
      return ["formatted", "raw"];
    case "csv":
      return ["table", "raw"];
    case "picture":
      return ["picture", "raw"];
    default: {
      const unknown: never = look;
      return unknown;
    }
  }
}

/** An answer's body, as it came or as it reads best, and the search in it. The body is not here:
 *  `BodyViewer` draws the rows in sight, which the core reads. */
export function BodyView({
  send,
  answer,
  shownAs,
  path: chosenPath,
  paths,
  fontSize,
  onShownAs,
  onPath,
}: {
  send: number;
  answer: AnswerItem;
  shownAs: ShownAs;
  /** What to show of it; empty for all. */
  path: string;
  paths: RecentPaths;
  fontSize: number;
  onShownAs: (shownAs: ShownAs) => void;
  onPath: (path: string) => void;
}) {
  const { t } = useTranslation("shell");
  const problemId = useId();
  const all = viewsOf(answer);
  const drawing = drawnHere(answer);
  const page = useOpenPage(send);
  const isPage = answer.drawing === "page";
  const [best] = all;
  // Only what can be laid out has paths.
  const hasPaths = best === "formatted";
  const path = hasPaths ? chosenPath : "";
  const filter = useFilter(send, path, paths);
  // What a path finds is laid out, or a table: it did not come so.
  const views = filter.found === null ? all : all.filter((view) => view === "formatted" || view === "table");
  const shown = views.find((view) => view === shownAs) ?? best;

  const [formatted, setFormatted] = useState<Formatted>({ kind: "making", long: false });
  useEffect(() => {
    if (shown !== "formatted") return;
    let gone = false;
    const saying = setTimeout(() => setFormatted({ kind: "making", long: true }), SAID_AFTER_MS);
    void commands.formatBody(send).then((result) => {
      clearTimeout(saying);
      if (gone) return;
      setFormatted(result.status === "ok" ? { kind: "made", size: result.data } : { kind: "failed", error: result.error });
    });
    return () => {
      gone = true;
      clearTimeout(saying);
    };
  }, [send, shown]);

  // Which of the core's two bodies has its rows in sight: one that cannot be laid out is shown as
  // it came.
  const laidOut = shown === "formatted" && formatted.kind !== "failed";
  const hasRows = shown === "formatted" || shown === "raw";
  const whole = shown === "bytes" ? sizeInBytes(answer.length) : !hasRows ? null : !laidOut ? answer : formatted.kind === "made" ? formatted.size : null;
  const { found } = filter;
  const size = filter.isFirst ? null : (found ?? whole);
  const view = useMemo((): BodyViewItem => (found !== null ? { filtered: { filter: found.filter } } : shown === "bytes" ? "bytes" : laidOut ? "formatted" : "raw"), [found, laidOut, shown]);

  const nameOf = (view: Shown): string => {
    if (view === "drawn") return t(`answer.drawnAs.${drawing ?? "svg"}`);
    return t(view === "table" ? "answer.tableView" : `answer.${view}`);
  };
  const choice = views.length > 1 && (
    <Segmented
      label={t("answer.views")}
      value={shown === best ? "best" : shown}
      options={views.map((view) => [view === best ? "best" : view, nameOf(view)] as const)}
      onChange={(to) => onShownAs(to === "formatted" || to === "picture" ? "best" : to)}
    />
  );
  const pathField = hasPaths && <PathField look={answer.look} path={path} filter={filter} paths={paths} problemId={problemId} onPath={onPath} />;
  const pathSays = (
    <>
      <PathProblem id={problemId} filter={filter} />
      {found?.found === 0 && <p className="answer-empty">{t("answer.path.nothing")}</p>}
    </>
  );
  if (shown === "table") {
    return (
      <TableView send={send} path={filter.isFirst || found?.found === 0 ? null : filter.path} fontSize={fontSize} views={choice} pathField={pathField}>
        {pathSays}
      </TableView>
    );
  }
  if (shown === "drawn" && drawing) return <DrawnBody send={send} drawing={drawing} views={choice} />;
  return (
    <BodyRows
      send={send}
      view={view}
      size={size}
      hasPlaces={hasPaths && found === null && shown !== "bytes"}
      fontSize={fontSize}
      views={
        <>
          {choice}
          {isPage && page.button}
        </>
      }
      path={pathField}
    >
      {isPage && page.said}
      {pathSays}
      {shown === "picture" && <Picture send={send} />}
      {shown === "formatted" && found === null && formatted.kind === "making" && formatted.long && (
        <p className="answer-empty" role="status">
          {t("answer.formatting")}
        </p>
      )}
      {shown === "formatted" && found === null && formatted.kind === "failed" && (
        <p className="answer-note" role="status">
          {t("answer.asItCame", { reason: errorText(t, formatted.error) })}
        </p>
      )}
    </BodyRows>
  );
}

/** An answer's picture. It goes from the core to its element, and never through React's state. */
function Picture({ send }: { send: number }) {
  const { t } = useTranslation("shell");
  const image = useRef<HTMLImageElement>(null);
  const [problem, setProblem] = useState<CommandError | null>(null);
  useEffect(() => {
    let gone = false;
    void commands.readPicture(send).then((result) => {
      if (gone || !image.current) return;
      if (result.status === "ok") image.current.src = result.data;
      else setProblem(result.error);
    });
    return () => {
      gone = true;
    };
  }, [send]);
  if (problem !== null) {
    return (
      <p className="answer-problem" role="alert">
        {errorText(t, problem)}
      </p>
    );
  }
  return (
    <div className="body-picture">
      <img ref={image} alt={t("answer.pictureAlt")} onError={() => setProblem({ kind: "notShown", problem: { kind: "broken" } })} />
    </div>
  );
}

/** The bar of an answer's body, and its rows with the search in them, once there are any. The body
 *  may still be coming: more rows are drawn after the ones that are here. */
export function BodyRows({
  send,
  view,
  size,
  hasPlaces,
  coming = false,
  fontSize,
  views,
  path,
  children,
}: {
  send: number;
  view: BodyViewItem;
  /** How long the body is in this view; `null` while there are no rows to show. */
  size: SizeItem | null;
  /** Whether the way to a place of it is a path of the answer. */
  hasPlaces: boolean;
  /** Whether more can come: the last rows are the ones to see. */
  coming?: boolean;
  fontSize: number;
  views: ReactNode;
  /** Where a path is written, if it can have one. */
  path: ReactNode;
  children: ReactNode;
}) {
  const { t } = useTranslation("shell");
  const host = useRef<HTMLDivElement>(null);
  const viewer = useRef<BodyViewer | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const [outcome, setOutcome] = useState<Outcome>(NONE);
  const [unread, setUnread] = useState<CommandError | null>(null);
  /** The way to the place that was chosen. */
  const [way, setWay] = useState<readonly string[] | null>(null);
  const found = useRef<FoundItem | null>(null);
  const searching = useRef(false);
  const written = useRef(text);
  written.current = text;
  const hasRows = size !== null;

  useEffect(() => {
    if (!host.current || size === null) return;
    const read = async (first: number, count: number) => {
      const result = await commands.readBody(send, view, { first, count });
      if (result.status === "ok") return result.data;
      // The viewer goes with its answer: only a body that is still here failed.
      if (viewer.current === drawn) setUnread(result.error);
      return null;
    };
    let asked = 0;
    const onPlace = async (row: number, column: number) => {
      asked += 1;
      const place = asked;
      const result = await commands.placeInBody(send, view, { row, column });
      // The last place that was chosen, in a body that is still here. One that is not well
      // written has no ways.
      if (viewer.current === drawn && place === asked) setWay(result.status === "ok" ? result.data : null);
    };
    const drawn = new BodyViewer(host.current, size, fontSize, coming, read, hasPlaces ? (row, column) => void onPlace(row, column) : null, view === "bytes" ? PLACE_DIGITS : null);
    viewer.current = drawn;
    return () => {
      viewer.current = null;
      drawn.destroy();
      // A match is a place in this view.
      found.current = null;
      setOutcome(NONE);
      setUnread(null);
      setWay(null);
    };
    // The size of its letters and how long it is now are given to the open viewer below, which
    // keeps its place.
  }, [send, view, hasRows, hasPlaces]);
  const font = useCodeFont();
  // It measures its letters again, which are others with another font.
  useEffect(() => viewer.current?.setFontSize(fontSize), [font, fontSize]);
  // Its last row can have more though there is not another one.
  useEffect(() => {
    if (size !== null) viewer.current?.grow(size);
  }, [size?.rows, size?.length]);

  const mark = (match: FoundItem | null) => {
    found.current = match;
    viewer.current?.show(match);
  };
  const find = async (forwards: boolean) => {
    const searched = viewer.current;
    if (text === "" || searching.current || searched === null || size === null) return;
    searching.current = true;
    const saying = setTimeout(() => setOutcome({ kind: "searching" }), SAID_AFTER_MS);
    const last = found.current;
    const start: SearchStartItem = forwards
      ? last === null
        ? { kind: "top" }
        : { kind: "after", offset: last.offset }
      : { kind: "before", offset: last?.offset ?? size.length };
    const result = await commands.findInBody(send, view, text, start);
    clearTimeout(saying);
    searching.current = false;
    if (written.current !== text || viewer.current !== searched) setOutcome(NONE);
    else if (result.status === "error") setOutcome({ kind: "failed", error: result.error });
    else {
      setOutcome(result.data === null ? { kind: "notFound" } : NONE);
      mark(result.data);
    }
  };
  const onFieldKey = (event: KeyboardEvent<HTMLInputElement>) => {
    // An Enter that ends the writing of a character is not a search: WebKit tells it by its code.
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
    // With Ctrl it is a command of the app.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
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
      <div className="body-bar">
        {views}
        {size !== null && view !== "bytes" && (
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
        )}
        {path}
      </div>
      {children}
      {unread !== null && (
        <p className="answer-problem" role="alert">
          {errorText(t, unread)}
        </p>
      )}
      <div ref={host} className="body-view" role="region" aria-label={t("answer.body")} tabIndex={0} hidden={size === null} />
      {way !== null && <PathOfPlace steps={way} />}
    </div>
  );
}
