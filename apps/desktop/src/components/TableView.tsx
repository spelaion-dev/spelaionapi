import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, type SortItem, type TableItem } from "../bindings";
import { useCodeFont } from "../codeFont";
import { errorText } from "../errorText";
import { TableViewer } from "../tableViewer";
import { Icon } from "./Icons";

/** How long something takes before it is said that it goes on. */
const SAID_AFTER_MS = 300;
/** How long after the last letter the rows are filtered. */
const FILTERED_AFTER_MS = 150;

/** Which rows are seen, and in what order. */
type Arrangement = { readonly filter: string; readonly sort: SortItem | null };
const AS_IT_CAME: Arrangement = { filter: "", sort: null };

type Said = { readonly kind: "none" } | { readonly kind: "text"; readonly text: string } | { readonly kind: "failed"; readonly error: CommandError };
const NOTHING: Said = { kind: "none" };

/** The order after another choice of a column: up, down, and as it came. */
function sortedBy(column: number, sort: SortItem | null): SortItem | null {
  if (sort?.column !== column) return { column, descending: false };
  return sort.descending ? null : { column, descending: true };
}

/** A list of an answer as a table: the answer's own, or the one that `path` finds. With `null`
 *  there is none to show. The table is not here: `TableViewer` draws the cells in sight, which the core reads. */
export function TableView({ send, path, fontSize, views, pathField, children }: { send: number; path: string | null; fontSize: number; views: ReactNode; pathField: ReactNode; children: ReactNode }) {
  const { t, i18n } = useTranslation("shell");
  const id = useId();
  const host = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const viewer = useRef<TableViewer | null>(null);
  /** The table whose rows are in sight, which its viewer reads. */
  const [table, setTable] = useState<TableItem | null>(null);
  const [isLong, setLong] = useState(false);
  const [failed, setFailed] = useState<CommandError | null>(null);
  const [said, setSaid] = useState<Said>(NOTHING);
  const [arrangement, setArrangement] = useState(AS_IT_CAME);
  const [text, setText] = useState("");

  const current = useRef({ table, sort: arrangement.sort, t, i18n });
  current.current = { table, sort: arrangement.sort, t, i18n };

  const put = (made: TableItem, sort: SortItem | null) => {
    setTable(made);
    const drawn = viewer.current;
    drawn?.show(made.seen, sort, async (first, count, firstColumn, columns) => {
      const result = await commands.readTable(send, made.table, { first, count, firstColumn, columns });
      if (result.status === "ok") return result.data;
      // The rows of before go with their arrangement: only the ones that are still here failed.
      if (viewer.current === drawn && current.current.table?.table === made.table) setSaid({ kind: "failed", error: result.error });
      return null;
    });
  };

  const copyCell = async (row: number, column: number) => {
    const { table, t } = current.current;
    if (table === null) return;
    const result = await commands.copyCell(send, table.table, row, column);
    if (result.status === "error") setSaid({ kind: "failed", error: result.error });
    else await write(result.data ?? "", t("answer.table.cellCopied"));
  };
  const write = async (copied: string, done: string) => {
    try {
      await navigator.clipboard.writeText(copied);
      setSaid({ kind: "text", text: done });
    } catch (error) {
      setSaid({ kind: "text", text: t("curl.notCopied", { detail: String(error) }) });
    }
  };
  const copyCellNow = useRef(copyCell);
  copyCellNow.current = copyCell;

  useEffect(() => {
    if (path === null) return;
    let gone = false;
    const saying = setTimeout(() => setLong(true), SAID_AFTER_MS);
    const make = async () => {
      const made = await commands.makeTable(send, path === "" ? null : path);
      const columns = made.status === "ok" && !gone ? await commands.tableColumns(send, made.data.table) : null;
      clearTimeout(saying);
      if (gone) return;
      setLong(false);
      if (made.status === "error") setFailed(made.error);
      else if (columns?.status === "error") setFailed(columns.error);
      else if (columns && host.current) {
        const { t, i18n } = current.current;
        const texts = { unnamed: (column: number) => t("answer.table.unnamed", { column: column.toLocaleString(i18n.language) }), rowNumber: t("answer.table.rowNumber") };
        host.current.hidden = false;
        viewer.current = new TableViewer(
          host.current,
          made.data.rows,
          columns.data,
          texts,
          fontSize,
          (column) => setArrangement((now) => ({ ...now, sort: sortedBy(column, now.sort) })),
          (row, column) => void copyCellNow.current(row, column),
        );
        put(made.data, null);
      }
    };
    void make();
    return () => {
      gone = true;
      clearTimeout(saying);
      viewer.current?.destroy();
      viewer.current = null;
      setTable(null);
      setLong(false);
      setFailed(null);
      setSaid(NOTHING);
      setArrangement(AS_IT_CAME);
      setText("");
    };
    // The size of its letters is given to the open viewer below, which keeps its place.
  }, [send, path]);
  // Another path takes the place of the one before by itself: this is when there is no table.
  useEffect(() => () => void commands.stopTable(send), [send]);
  const font = useCodeFont();
  // It measures its letters again, which are others with another font.
  useEffect(() => viewer.current?.setFontSize(fontSize), [font, fontSize]);

  useEffect(() => {
    if (text === arrangement.filter) return;
    const later = setTimeout(() => setArrangement((now) => ({ ...now, filter: text })), FILTERED_AFTER_MS);
    return () => clearTimeout(later);
  }, [text, arrangement.filter]);

  const arranged = useRef(AS_IT_CAME);
  useEffect(() => {
    const { table } = current.current;
    if (table === null) {
      arranged.current = AS_IT_CAME;
      return;
    }
    if (arranged.current === arrangement) return;
    arranged.current = arrangement;
    let gone = false;
    setSaid(NOTHING);
    void commands.arrangeTable(send, arrangement.filter, arrangement.sort).then((result) => {
      if (gone) return;
      if (result.status === "ok") put(result.data, arrangement.sort);
      else setSaid({ kind: "failed", error: result.error });
    });
    return () => {
      gone = true;
    };
  }, [send, arrangement]);

  const copy = async () => {
    if (table === null) return;
    const result = await commands.copyTable(send, table.table);
    if (result.status === "error") setSaid({ kind: "failed", error: result.error });
    else await write(result.data, t("answer.table.copied"));
  };
  const save = async () => {
    if (table === null) return;
    const result = await commands.saveTable(send, table.table);
    if (result.status === "error") setSaid({ kind: "failed", error: result.error });
    else if (result.data !== null) setSaid({ kind: "text", text: t("answer.table.saved", { file: result.data }) });
  };

  const number = (amount: number) => amount.toLocaleString(i18n.language);
  const amount = (): string => {
    if (table === null) return "";
    if (arrangement.filter === "") return t("answer.table.rows", { amount: number(table.rows) });
    return t("answer.table.seen", { amount: number(table.seen), rows: number(table.rows) });
  };
  return (
    <div
      className="body-panel"
      onKeyDown={(event) => {
        if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.key.toLowerCase() !== "f") return;
        event.preventDefault();
        field.current?.focus();
        field.current?.select();
      }}
    >
      <div className="body-bar">
        {views}
        {table !== null && (
          <div className="body-search" role="search">
            <input
              ref={field}
              type="text"
              className="input body-search-field table-filter"
              aria-label={t("answer.table.filter")}
              placeholder={t("answer.table.filter")}
              spellCheck={false}
              autoComplete="off"
              value={text}
              onChange={(event) => setText(event.target.value)}
            />
            <button type="button" className="icon-button" aria-label={t("answer.table.copy")} title={t("answer.table.copy")} onClick={() => void copy()}>
              <Icon name="copy" />
            </button>
            <button type="button" className="icon-button" aria-label={t("answer.table.save")} title={t("answer.table.save")} onClick={() => void save()}>
              <Icon name="save" />
            </button>
            <p className="body-search-outcome" role="status">
              {amount()}
            </p>
          </div>
        )}
        {pathField}
      </div>
      {children}
      {isLong && (
        <p className="answer-empty" role="status">
          {t("answer.table.making")}
        </p>
      )}
      {failed !== null && <p className="answer-empty">{errorText(t, failed)}</p>}
      {said.kind === "text" && (
        <p className="answer-note" role="status">
          {said.text}
        </p>
      )}
      {said.kind === "failed" && (
        <p className="answer-problem" role="alert">
          {errorText(t, said.error)}
        </p>
      )}
      <div ref={host} id={id} className="body-view table-view" role="grid" aria-label={t("answer.table.label")} aria-readonly="true" tabIndex={0} hidden={table === null} />
    </div>
  );
}
