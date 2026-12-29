import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type AnswerItem, commands, type CommandError_Serialize as CommandError, type FilteredItem } from "../bindings";
import { errorText } from "../errorText";
import type { RecentPaths } from "../useRecentPaths";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";

/** How long something takes before it is said that it goes on. */
const SAID_AFTER_MS = 300;

type Looking = { readonly kind: "idle" } | { readonly kind: "looking"; readonly long: boolean } | { readonly kind: "failed"; readonly error: CommandError };
const IDLE: Looking = { kind: "idle" };

export type Filter = {
  readonly looking: Looking;
  /** What the last path found; `null` while the whole answer is what is shown. */
  readonly found: FilteredItem | null;
  /** The path that found it; empty while the whole answer is what is shown. */
  readonly path: string;
  /** The answer came with a path to look for in it, which has not ended yet. */
  readonly isFirst: boolean;
};

const WHOLE: Filter = { looking: IDLE, found: null, path: "", isFirst: false };

/** What `path` finds in an answer: the core looks for it, and keeps it. */
export function useFilter(send: number, path: string, paths: RecentPaths): Filter {
  const [filter, setFilter] = useState<Filter>({ ...WHOLE, isFirst: path !== "" });
  const keep = useRef(paths.keep);
  keep.current = paths.keep;
  useEffect(() => {
    if (path === "") return;
    let gone = false;
    setFilter((now) => ({ ...now, looking: { kind: "looking", long: false } }));
    const saying = setTimeout(() => setFilter((now) => ({ ...now, looking: { kind: "looking", long: true } })), SAID_AFTER_MS);
    void commands.filterBody(send, path).then((result) => {
      clearTimeout(saying);
      if (gone) return;
      if (result.status === "error") setFilter({ ...WHOLE, looking: { kind: "failed", error: result.error } });
      else {
        setFilter({ looking: IDLE, found: result.data, path, isFirst: false });
        keep.current(path, "used");
      }
    });
    return () => {
      gone = true;
      clearTimeout(saying);
    };
  }, [send, path]);
  const isOn = path !== "";
  useEffect(() => {
    if (!isOn) return;
    // Another path takes the place of the one before by itself: this is when there is none.
    return () => {
      void commands.stopFilter(send);
      setFilter(WHOLE);
    };
  }, [send, isOn]);
  return filter;
}

/** Where a path goes wrong, if it is known. */
function mistakeAt(error: CommandError): number | null {
  if (error.kind !== "noPath") return null;
  switch (error.problem.kind) {
    case "written":
    case "prefix":
      return error.problem.at;
    case "stopped":
    case "notOne":
    case "malformed":
    case "tooLong":
    case "tooDeep":
    case "tooMany":
    case "notRun":
      return null;
    default: {
      const unknown: never = error.problem;
      return unknown;
    }
  }
}

/** Where a path is written, and the ones of before. Its problem goes under the bar, by itself:
 *  `PathProblem`, with the id `problemId`. */
export function PathField({
  look,
  path,
  filter: { looking, found },
  paths,
  problemId,
  onPath,
}: {
  look: AnswerItem["look"];
  path: string;
  filter: Filter;
  paths: RecentPaths;
  problemId: string;
  onPath: (path: string) => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const [written, setWritten] = useState(path);
  const [menuAt, setMenuAt] = useState<{ readonly x: number; readonly y: number } | null>(null);
  const field = useRef<HTMLInputElement>(null);
  const error = looking.kind === "failed" ? looking.error : null;
  useEffect(() => {
    const at = error === null ? null : mistakeAt(error);
    if (at !== null && document.activeElement === field.current) field.current?.setSelectionRange(at, at);
  }, [error]);

  const apply = (to: string) => {
    setWritten(to);
    onPath(to.trim() === "" ? "" : to);
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    // An Enter that ends the writing of a character is not one: WebKit tells it by its code.
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    apply(written);
  };
  const said = (): string => {
    if (looking.kind === "looking" && looking.long) return t("answer.path.looking");
    if (looking.kind !== "idle" || found === null) return "";
    return t("answer.path.found", { amount: found.found.toLocaleString(i18n.language) });
  };

  const isPinned = paths.known.some((one) => one.pinned && one.path === path);
  const firstRecent = paths.known.findIndex((one) => !one.pinned);
  const items: readonly MenuItem[] = [
    ...paths.known.map((one, at): MenuItem => ({
      id: `path-${one.path}`,
      label: one.path,
      checked: one.path === path,
      separatorBefore: at > 0 && at === firstRecent,
      onSelect: () => apply(one.path),
    })),
    ...(found !== null && path !== ""
      ? [{ id: "pin", label: t(isPinned ? "answer.path.unpin" : "answer.path.pin"), separatorBefore: paths.known.length > 0, onSelect: () => paths.keep(path, isPinned ? "unpinned" : "pinned") }]
      : []),
  ];
  const isLooking = looking.kind === "looking";
  const clear = t(isLooking ? "answer.path.stop" : "answer.path.clear");
  return (
    <div className="body-path">
      <input
        ref={field}
        type="text"
        className="input body-path-field"
        aria-label={t("answer.path.label")}
        aria-invalid={error !== null}
        aria-describedby={error === null ? undefined : problemId}
        placeholder={t(look === "xml" ? "answer.path.exampleXml" : "answer.path.exampleJson")}
        spellCheck={false}
        autoComplete="off"
        value={written}
        onChange={(event) => setWritten(event.target.value)}
        onKeyDown={onKey}
      />
      {path !== "" && (
        // What is written stays when it is only stopped.
        <button type="button" className="icon-button" aria-label={clear} title={clear} onClick={() => (isLooking ? onPath("") : apply(""))}>
          <Icon name="close" />
        </button>
      )}
      {items.length > 0 && (
        <button
          type="button"
          className="icon-button"
          aria-label={t("answer.path.recent")}
          title={t("answer.path.recent")}
          aria-haspopup="menu"
          aria-expanded={menuAt !== null}
          onClick={(event) => {
            const box = event.currentTarget.getBoundingClientRect();
            setMenuAt({ x: box.left, y: box.bottom });
          }}
        >
          <Icon name="history" />
        </button>
      )}
      <p className="body-search-outcome" role="status">
        {said()}
      </p>
      {menuAt !== null && <Menu x={menuAt.x} y={menuAt.y} label={t("answer.path.recent")} items={items} onClose={() => setMenuAt(null)} />}
    </div>
  );
}

export function PathProblem({ id, filter: { looking } }: { id: string; filter: Filter }) {
  const { t } = useTranslation("shell");
  if (looking.kind !== "failed") return null;
  return (
    <p id={id} className="body-path-problem" role="alert">
      {errorText(t, looking.error)}
    </p>
  );
}

/** The way from the root to a place of the answer, to be copied as a path. */
export function PathOfPlace({ steps }: { steps: readonly string[] }) {
  const { t } = useTranslation("shell");
  const [outcome, setOutcome] = useState("");
  const id = useId();
  const path = steps.join("");
  useEffect(() => setOutcome(""), [path]);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(path);
      setOutcome(t("curl.copied"));
    } catch (error) {
      setOutcome(t("curl.notCopied", { detail: String(error) }));
    }
  };
  return (
    <div className="body-place">
      <ol className="body-place-steps" aria-label={t("answer.place.label")}>
        {steps.map((step, at) => (
          <li key={`${id}-${at}`}>{step.replace(/^[./]/, "")}</li>
        ))}
      </ol>
      <button type="button" className="icon-button" aria-label={t("answer.place.copy")} title={t("answer.place.copy")} onClick={() => void copy()}>
        <Icon name="copy" />
      </button>
      <p className="body-search-outcome" role="status">
        {outcome}
      </p>
    </div>
  );
}
