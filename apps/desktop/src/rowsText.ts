// The rows of a table as a text that is edited whole, one `name: value` on each line. Going to the
// text and back loses nothing, so what a line alone cannot say has its own mark at the start:
//
//   # What the row below is for
//   name: value
//   // name: a row that is turned off
//   name:
//   | a value
//   |   of more than one line, or with spaces at its ends
//   "a:name": one that a line would read as something else, as in JSON
//
// and in a body in parts, whose rows can be files and say what they are:
//
//   photo: < photo.png
//   ;type=image/png
//
// A text that comes from somewhere else is read as well as it can be: a line is never refused.

/** The tables that can be edited as text. */
export type RowsKind = "parameter" | "header" | "field" | "part";

/** What a row says, whichever its table is. */
export type SaidRow = {
  readonly name: string;
  /** `null` for a parameter that is only a name, and for a row with nothing in it. With `isFile`, the file's name. */
  readonly value: string | null;
  readonly enabled: boolean;
  readonly description: string | null;
  readonly isFile: boolean;
  /** Of a part; empty for what it usually is. */
  readonly contentType: string;
};

/** What a row that is not one of a body's parts does not have. */
export const NOT_A_PART = { isFile: false, contentType: "" } as const;

/** `row` as its text can say it: only a parameter tells no value from an empty one. */
export function plainly(row: SaidRow, kind: RowsKind): SaidRow {
  if (kind === "parameter" || row.isFile) return row;
  const value = row.value ?? "";
  return { ...row, value: row.name === "" && value === "" ? null : value };
}

/** Whether a row has nothing, so that no line is written for it. */
export function isEmpty(row: SaidRow): boolean {
  return row.name === "" && row.value === null && row.description === null && !row.isFile && row.contentType === "";
}

/** What a line starts with when it is not a name. */
const MARK = /^(?:\/\/|[#|;"])/;
/** What a line cannot have: it would end it, or be lost in the editor. */
const NOT_IN_LINE = /[^\P{Cc}\t]/u;
const NOT_IN_LINES = /[^\P{Cc}\t\n]/u;
const FILE = /^<(?:\s+|$)/;
const TYPE = /^;\s*type\s*=\s*(.*)$/isu;
const QUOTED = /^"(?:[^"\\]|\\.)*"/u;

const isPlain = (text: string) => text === text.trim() && !NOT_IN_LINE.test(text);

function nameText(name: string, isAlone: boolean): string {
  const isQuoted = !isPlain(name) || name.includes(":") || MARK.test(name) || (isAlone && name === "");
  return isQuoted ? JSON.stringify(name) : name;
}

/** Lines that all start with `mark`, for a text that can have more than one. */
function marked(mark: string, text: string): string[] {
  if (NOT_IN_LINES.test(text)) return [mark + JSON.stringify(text)];
  return text.split("\n").map((line) => (line === "" ? mark : `${mark} ${line}`));
}

function linesOf(row: SaidRow, kind: RowsKind): string[] {
  const { name, value, enabled, description, isFile, contentType } = row;
  const lines = description === null ? [] : marked("#", description);
  const start = (enabled ? "" : "// ") + nameText(name, value === null);
  if (value === null) lines.push(start);
  else {
    const isInLine = isPlain(value) && (isFile || kind !== "part" || !FILE.test(value));
    const said = [`${start}:`, ...(isFile ? ["<"] : []), ...(isInLine && value !== "" ? [value] : [])];
    lines.push(said.join(" "));
    if (!isInLine) lines.push(...marked("|", value));
  }
  if (contentType !== "") lines.push(`;type=${isPlain(contentType) && !contentType.startsWith('"') ? contentType : JSON.stringify(contentType)}`);
  return lines;
}

export function textOf(rows: readonly SaidRow[], kind: RowsKind): string {
  const said = rows.map((row) => plainly(row, kind)).filter((row) => !isEmpty(row));
  return said.flatMap((row) => linesOf(row, kind)).join("\n");
}

/** The text that is written as in JSON at the start of `line`, and what is after it. */
function quotedIn(line: string): { readonly text: string; readonly rest: string } | null {
  const [quoted] = QUOTED.exec(line) ?? [];
  if (quoted === undefined) return null;
  try {
    return { text: JSON.parse(quoted) as string, rest: line.slice(quoted.length).trim() };
  } catch {
    return null;
  }
}

/** What a line says after its mark. */
function afterMark(line: string): string {
  const quoted = quotedIn(line);
  if (quoted !== null && quoted.rest === "") return quoted.text;
  return line.startsWith(" ") ? line.slice(1) : line;
}

/** A line that is a row, without what turns it off. */
function rowIn(line: string, kind: RowsKind): Pick<SaidRow, "name" | "value" | "isFile"> {
  const quoted = quotedIn(line);
  let name: string;
  let value: string | null;
  if (quoted !== null && (quoted.rest === "" || quoted.rest.startsWith(":"))) {
    name = quoted.text;
    value = quoted.rest === "" ? null : quoted.rest.slice(1).trim();
  } else {
    const colon = line.indexOf(":");
    name = (colon < 0 ? line : line.slice(0, colon)).trim();
    value = colon < 0 ? null : line.slice(colon + 1).trim();
  }
  const isFile = kind === "part" && value !== null && FILE.test(value);
  return { name, value: isFile ? (value?.replace(FILE, "") ?? "") : value, isFile };
}

/** The rows that a text says, in order. */
export function rowsIn(text: string, kind: RowsKind): SaidRow[] {
  const rows: SaidRow[] = [];
  let about: string[] = [];
  /** Whether the value of the last row has a line already, for the next one to go after. */
  let isBegun = false;
  const description = () => (about.length === 0 ? null : about.join("\n"));
  /** With the last row changed, once there is one that no description comes after. */
  const change = (make: (row: SaidRow) => SaidRow): boolean => {
    const last = rows[rows.length - 1];
    if (last === undefined || about.length > 0) return false;
    rows[rows.length - 1] = make(last);
    return true;
  };
  for (const whole of text.split(/\r\n?|\n/)) {
    const line = whole.trimStart();
    if (line === "") continue;
    if (line.startsWith("#")) {
      about.push(afterMark(line.slice(1)));
      continue;
    }
    if (line.startsWith("|")) {
      const more = afterMark(line.slice(1));
      const before = isBegun;
      if (change((row) => ({ ...row, value: before ? `${row.value ?? ""}\n${more}` : more }))) {
        isBegun = true;
        continue;
      }
    }
    const type = kind === "part" ? TYPE.exec(line)?.[1]?.trim() : undefined;
    if (type !== undefined) {
      const quoted = quotedIn(type);
      const contentType = quoted?.rest === "" ? quoted.text : type;
      if (change((row) => ({ ...row, contentType }))) continue;
    }
    const isOff = line.startsWith("//");
    const said = (isOff ? line.slice(2) : line).trim();
    if (said === "") continue;
    const row = rowIn(said, kind);
    rows.push({ ...NOT_A_PART, ...row, enabled: !isOff, description: description() });
    about = [];
    isBegun = (row.value ?? "") !== "";
  }
  // A description with no row below it is still there.
  if (about.length > 0) rows.push({ ...NOT_A_PART, name: "", value: null, enabled: true, description: description() });
  return rows.map((row) => plainly(row, kind)).filter((row) => !isEmpty(row));
}
