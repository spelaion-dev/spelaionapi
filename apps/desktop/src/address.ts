// An address and the rows of its query are the same thing seen twice, and what is sent is what
// the address says (ADR-002). Each row keeps its part as it is written in the address, so only
// what the person edits is written again. The core reads the same cases
// (`crates/spelaionapi-core/tests/fixtures/addresses.json`).
import type { RowItem_Serialize as RowItem } from "./bindings";

/** A row of a table: a header, or a parameter. */
export type Row = {
  readonly id: number;
  readonly name: string;
  readonly value: string;
  /** Turned off: it stays in the table and is not sent. */
  readonly enabled: boolean;
  /** What its file says it is for; `null` when it says nothing. */
  readonly description: string | null;
};

/** A parameter of the query. */
export type Parameter = Row & {
  /** Its part of the address, `name=value`; empty while the row has nothing. */
  readonly written: string;
};

/** What a request has of its address. The rows that are turned on are the query's, in order. */
export type Address = {
  readonly address: string;
  readonly query: readonly Parameter[];
  /** The value of each `{name}` of the path. */
  readonly path: Readonly<Record<string, string>>;
  /** The next row's id. */
  readonly nextRow: number;
};

/** What is before the query, the query without its `?`, and from the `#` on. */
function split(address: string): { readonly before: string; readonly query: string; readonly after: string } {
  // The core takes away the spaces at the ends.
  const text = address.trimEnd();
  const hash = text.indexOf("#");
  const whole = hash < 0 ? text : text.slice(0, hash);
  const mark = whole.indexOf("?");
  return {
    before: mark < 0 ? whole : whole.slice(0, mark),
    query: mark < 0 ? "" : whole.slice(mark + 1),
    after: hash < 0 ? "" : text.slice(hash),
  };
}

/** What a part says. A `%` that encodes nothing is a `%`. */
export function decoded(part: string): string {
  return part.replaceAll("+", " ").replace(/(?:%[\da-f]{2})+/gi, (run) => {
    try {
      return decodeURIComponent(run);
    } catch {
      return run;
    }
  });
}

/** `text` as a part of a query: only what would mean something else is encoded, so the address
 *  can still be read. */
function encoded(text: string, isName: boolean): string {
  return text.replace(isName ? /[%&#+=\s\p{Cc}]/gu : /[%&#+\s\p{Cc}]/gu, (letter) => encodeURIComponent(letter));
}

function parameter(id: number, written: string, description: string | null = null): Parameter {
  const equals = written.indexOf("=");
  return {
    id,
    name: decoded(equals < 0 ? written : written.slice(0, equals)),
    value: equals < 0 ? "" : decoded(written.slice(equals + 1)),
    enabled: true,
    description,
    written,
  };
}

function inAddress(row: Parameter): boolean {
  return row.enabled && row.written !== "";
}

function withRows(state: Address, query: readonly Parameter[]): Address {
  const { before, after } = split(state.address);
  const parts = query.filter(inAddress).map((row) => row.written);
  return { ...state, query, address: before + (parts.length > 0 ? `?${parts.join("&")}` : "") + after };
}

/** With the address as the person has just written it. Each row that is still in it goes on being
 *  the same one, and those that are turned off stay where they were. */
export function withAddress(state: Address, address: string): Address {
  const parts = split(address).query.split("&").filter((part) => part !== "");
  const old = state.query.filter(inAddress);
  const most = Math.min(old.length, parts.length);
  let head = 0;
  while (head < most && old[head]?.written === parts[head]) head += 1;
  let tail = 0;
  while (tail < most - head && old[old.length - 1 - tail]?.written === parts[parts.length - 1 - tail]) tail += 1;

  // Between what is the same at both ends, each row takes the part in its place.
  const changed = parts.slice(head, parts.length - tail);
  let { nextRow } = state;
  const query: Parameter[] = [];
  const addRest = () => {
    for (const part of changed.splice(0)) {
      query.push(parameter(nextRow, part));
      nextRow += 1;
    }
  };
  let at = 0;
  for (const row of state.query) {
    if (!inAddress(row)) {
      query.push(row);
      continue;
    }
    if (at === old.length - tail) addRest();
    if (at < head || at >= old.length - tail) query.push(row);
    else {
      const part = changed.shift();
      if (part !== undefined) query.push(parameter(row.id, part, row.description));
      if (at === old.length - tail - 1) addRest();
    }
    at += 1;
  }
  addRest();
  return { address, query, path: renamed(state.path, pathNames(state.address), pathNames(address)), nextRow };
}

/** With these rows, in this order: the address says them. */
export function withQuery(state: Address, query: readonly Parameter[], nextRow = state.nextRow): Address {
  return withRows({ ...state, nextRow }, query);
}

/** What a parameter says: with no `=` it has no value, which is not the same as an empty one. */
export function valueOf({ value, written }: Pick<Parameter, "value" | "written">): string | null {
  return written.includes("=") ? value : null;
}

/** `row` with another name and value: the half that is the same stays as it was written. */
export function parameterSaying(row: Parameter, name: string, value: string | null): Parameter {
  const equals = row.written.indexOf("=");
  const [nameNow, valueNow] = equals < 0 ? [row.written, null] : [row.written.slice(0, equals), row.written.slice(equals + 1)];
  const start = name === row.name ? nameNow : encoded(name, true);
  const end = valueNow !== null && value === row.value ? valueNow : encoded(value ?? "", false);
  return { ...row, name, value: value ?? "", written: value === null ? start : `${start}=${end}` };
}

/** With a row of the query changed; `id` can be `nextRow`, for a new one at the end. */
export function withParameter(state: Address, id: number, change: Partial<Omit<Row, "id">>): Address {
  const found = state.query.find((row) => row.id === id);
  const row = found ?? { id, name: "", value: "", enabled: true, description: null, written: "" };
  const next = { ...row, ...change };
  const equals = row.written.indexOf("=");
  // The half that was not edited stays as it was written.
  const name = change.name === undefined ? row.written.slice(0, equals < 0 ? undefined : equals) : encoded(change.name, true);
  const value = change.value === undefined ? (equals < 0 ? null : row.written.slice(equals + 1)) : encoded(change.value, false);
  const empty = next.name === "" && next.value === "";
  const written = empty ? "" : value === null || (value === "" && equals < 0) ? name : `${name}=${value}`;
  const edited = { ...next, written };
  if (found === undefined) return withRows({ ...state, nextRow: id + 1 }, [...state.query, edited]);
  return withRows(state, state.query.map((one) => (one.id === id ? edited : one)));
}

export function withoutParameter(state: Address, id: number): Address {
  return withRows(state, state.query.filter((row) => row.id !== id));
}

/** The address of a saved request, which its file has in parts. */
export function addressOf(url: string, query: readonly RowItem[], path: Address["path"]): Address {
  const rows = query.map(({ name, value, enabled, description }, at): Parameter => {
    const written = encoded(name, true) + (value === null ? "" : `=${encoded(value, false)}`);
    return { id: at + 1, name, value: value ?? "", enabled, description, written };
  });
  return withRows({ address: url, query: [], path, nextRow: rows.length + 1 }, rows);
}

/** The parts of an address, as a file has them. What is from the `#` on is never sent, so it is
 *  not one of them. */
export function partsOf({ address, query }: Address): { readonly url: string; readonly query: RowItem[] } {
  return {
    url: split(address).before.trimStart(),
    query: query
      .filter((row) => row.written !== "")
      .map(({ name, value, enabled, description, written }) => ({ name, value: valueOf({ value, written }), enabled, description })),
  };
}

/** The names between braces in the path, once each, in order. */
export function pathNames(address: string): readonly string[] {
  const path = split(address)
    .before.trimStart()
    .replaceAll(/\{\{[^{}]*\}\}/g, "")
    .replace(/^(?:[a-z][\w+.-]*)?:\/\/[^/]*/i, "");
  return [...new Set([...path.matchAll(/\{([\w.-]+)\}/g)].map((match) => match[1] ?? ""))];
}

/** The path's values once its names are others: when only one has changed, it was renamed. */
function renamed(path: Address["path"], before: readonly string[], after: readonly string[]): Address["path"] {
  const [from, ...others] = before.filter((name) => !after.includes(name));
  const [to, ...more] = after.filter((name) => !before.includes(name));
  if (from === undefined || to === undefined || others.length > 0 || more.length > 0) return path;
  const { [from]: value, ...rest } = path;
  return value === undefined || rest[to] !== undefined ? path : { ...rest, [to]: value };
}
