// What is done to the rows of a request's table all at once: writing them as text, moving one, and
// giving a field several files.
import { BLANK_PARAMETER, type Parameter, parameterSaying, type Row, valueOf, withQuery } from "./address.ts";
import { BLANK_PART, type PartRow, withPart, type Written } from "./drafts.ts";
import { isEmpty, NOT_A_PART, plainly, type RowsKind, rowsIn, type SaidRow, textOf } from "./rowsText.ts";

/** What each table's rows are, by its kind. */
type RowOf = { parameter: Parameter; header: Row; field: Row; part: PartRow };

/** How a kind of table is read and written. */
type Table<T extends Row> = {
  readonly rows: (now: Written) => readonly T[];
  readonly withRows: (now: Written, rows: readonly T[], nextRow: number) => Partial<Written>;
  readonly said: (row: T) => SaidRow;
  /** `row` once it says this; what it has and does not say, such as how it is written, stays. */
  readonly saying: (row: T, said: SaidRow) => T;
  readonly blank: Omit<T, "id">;
};

const BLANK_ROW: Omit<Row, "id"> = { name: "", value: "", enabled: true, description: null };
const saidRow = ({ name, value, enabled, description }: Row): SaidRow => ({ ...NOT_A_PART, name, value, enabled, description });
const PLAIN = {
  said: saidRow,
  saying: (row: Row, { name, value, enabled, description }: SaidRow): Row => ({ ...row, name, value: value ?? "", enabled, description }),
  blank: BLANK_ROW,
};

const TABLES: { readonly [Kind in RowsKind]: Table<RowOf[Kind]> } = {
  parameter: {
    rows: (now) => now.query,
    withRows: (now, rows, nextRow) => withQuery(now, rows, nextRow),
    said: (row) => ({ ...saidRow(row), value: valueOf(row) }),
    saying: (row, { name, value, enabled, description }) => ({ ...parameterSaying(row, name, value), enabled, description }),
    blank: BLANK_PARAMETER,
  },
  header: { ...PLAIN, rows: (now) => now.headers, withRows: (_, headers, nextRow) => ({ headers, nextRow }) },
  field: { ...PLAIN, rows: (now) => now.body.fields, withRows: (now, fields, nextRow) => ({ body: { ...now.body, fields }, nextRow }) },
  part: {
    rows: (now) => now.body.parts,
    withRows: (now, parts, nextRow) => ({ body: { ...now.body, parts }, nextRow }),
    said: (row) => ({ ...saidRow(row), value: row.isFile ? row.file : row.value, isFile: row.isFile, contentType: row.contentType }),
    saying: (row, { name, value, enabled, description, isFile, contentType }) => ({ ...row, name, enabled, description, isFile, contentType, ...(isFile ? { file: value ?? "" } : { value: value ?? "" }) }),
    blank: BLANK_PART,
  },
};

/** What the table's rows say, without those that have nothing. */
function saidIn<Kind extends RowsKind>(now: Written, kind: Kind): SaidRow[] {
  const table: Table<RowOf[Kind]> = TABLES[kind];
  return table.rows(now).map((row) => plainly(table.said(row), kind)).filter((row) => !isEmpty(row));
}

export function textIn(now: Written, kind: RowsKind): string {
  return textOf(saidIn(now, kind), kind);
}

const keyOf = ({ name, value, enabled, description, isFile, contentType }: SaidRow) => JSON.stringify([name, value, enabled, description, isFile, contentType]);

/** Whether `text` says what the table has. */
export function isSaidBy(now: Written, kind: RowsKind, text: string): boolean {
  const [rows, said] = [saidIn(now, kind), rowsIn(text, kind)];
  return rows.length === said.length && rows.every((row, at) => keyOf(row) === keyOf(said[at] as SaidRow));
}

/** With the rows that `text` says. A row that was there goes on being the same one, whole; so is one
 *  that `before` had, as a line that is in the way of another one while that is typed. */
export function withText<Kind extends RowsKind>(now: Written, kind: Kind, text: string, before: Written = now): Partial<Written> {
  const table: Table<RowOf[Kind]> = TABLES[kind];
  const said = rowsIn(text, kind);
  let left = table.rows(now);
  const found = new Map<number, RowOf[Kind]>();
  /** Gives each line that has no row yet the first one that is left with the same key. */
  const take = (ofRow: (row: RowOf[Kind]) => string, ofLine: (said: SaidRow) => string) => {
    const waiting = new Map<string, RowOf[Kind][]>();
    for (const row of left) waiting.set(ofRow(row), [...(waiting.get(ofRow(row)) ?? []), row]);
    said.forEach((one, at) => {
      const row = found.has(at) ? undefined : waiting.get(ofLine(one))?.shift();
      if (row !== undefined) found.set(at, row);
    });
    const taken = new Set(found.values());
    left = left.filter((row) => !taken.has(row));
  };
  const saidBy = (row: RowOf[Kind]) => keyOf(plainly(table.said(row), kind));
  take(saidBy, keyOf);
  const rest = left;
  left = table.rows(before);
  take(saidBy, keyOf);
  const taken = new Set([...found.values()].map(({ id }) => id));
  left = rest.filter(({ id }) => !taken.has(id));
  take((row) => row.name, (one) => one.name);
  // One that is left on each side is one that has another name now.
  if (said.length - found.size === 1 && left.length === 1) take(() => "", () => "");
  let { nextRow } = now;
  const ids = new Set<number>();
  const rows = said.map((one, at): RowOf[Kind] => {
    const row = found.get(at);
    const id = row === undefined || ids.has(row.id) ? nextRow : row.id;
    ids.add(id);
    nextRow = Math.max(nextRow, id + 1);
    return table.saying({ ...(row ?? table.blank), id } as RowOf[Kind], one);
  });
  return table.withRows(now, rows, nextRow);
}

/** With row `id` at position `to`, counted once it is taken out, or as near as it can go. */
export function withRowMoved<Kind extends RowsKind>(now: Written, kind: Kind, id: number, to: number): Partial<Written> {
  const table: Table<RowOf[Kind]> = TABLES[kind];
  const rows = table.rows(now);
  const row = rows.find((one) => one.id === id);
  if (row === undefined) return {};
  const rest = rows.filter((one) => one.id !== id);
  const at = Math.max(0, Math.min(to, rest.length));
  return table.withRows(now, [...rest.slice(0, at), row, ...rest.slice(at)], now.nextRow);
}

/** With `files` in part `id`, which can be the blank one: the first is its own, and each of the
 *  others is in a row below it for the same field. */
export function withPartFiles(now: Written, id: number, files: readonly string[]): Partial<Written> {
  const [file, ...others] = files;
  if (file === undefined) return {};
  const first = { ...now, ...withPart(now, id, { isFile: true, file }) };
  const { parts } = first.body;
  const at = parts.findIndex((part) => part.id === id);
  const { name = "", enabled = true, contentType = "" } = parts[at] ?? {};
  let { nextRow } = first;
  const more = others.map((file): PartRow => ({ ...BLANK_PART, id: nextRow++, name, enabled, contentType, isFile: true, file }));
  return { body: { ...first.body, parts: [...parts.slice(0, at + 1), ...more, ...parts.slice(at + 1)] }, nextRow };
}
