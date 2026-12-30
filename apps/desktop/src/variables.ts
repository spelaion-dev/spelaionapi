// `{{name}}` in what is being written: where each variable is, which one the cursor is in, and
// what can complete one that is started. The core reads them the same way when it sends
// (`crates/spelaionapi-core/src/collections/template.rs`), and what each is worth is its own to say.

/** A stretch of a text. `made` is `{{$name}}`, a value that is made up when it is sent. `mistyped` is a `{{` that starts no variable: the core refuses to send it. */
export type Piece = { readonly kind: "text" | "variable" | "made" | "mistyped"; readonly from: number; readonly to: number };

/** Letters, digits, `_`, `-` and `.`. */
const NAME = /^[\w.-]+$/;

/** A `$`, and then what a name has or `:` and `+`: `$isoTimestamp:+2d`. */
const MADE = /^\$[\w.:+-]+$/;

export function isVariableName(name: string): boolean {
  return NAME.test(name);
}

/** The pieces of `text`, in order, with none empty. */
export function pieces(text: string): Piece[] {
  const found: Piece[] = [];
  const add = (kind: Piece["kind"], from: number, to: number) => {
    if (to > from) found.push({ kind, from, to });
  };
  let at = 0;
  for (let start = text.indexOf("{{"); start >= 0; start = text.indexOf("{{", at)) {
    add("text", at, start);
    const end = text.indexOf("}}", start + 2);
    const name = end < 0 ? "" : text.slice(start + 2, end);
    const kind = isVariableName(name) ? "variable" : MADE.test(name) ? "made" : "mistyped";
    at = kind === "mistyped" ? start + 2 : end + 2;
    add(kind, start, at);
  }
  add("text", at, text.length);
  return found;
}

/** The name of the variable, or of what is made up, that `piece` of `text` is. */
export function nameOf(text: string, piece: Piece): string {
  return text.slice(piece.from + 2, piece.to - 2);
}

/** Whether `written`, as `$guid.order`, is one of `all`, by its name alone: the core looks at the
 *  rest when it is sent. */
export function isMadeUp(written: string, all: readonly { readonly name: string }[]): boolean {
  const nameIn = (text: string) => text.split(/[.:]/, 1)[0];
  return all.some(({ name }) => nameIn(name) === nameIn(written));
}

export type Found = { readonly name: string; readonly from: number; readonly to: number };

/** The variables of `text`, in order. */
export function variablesIn(text: string): Found[] {
  return pieces(text)
    .filter(({ kind }) => kind === "variable")
    .map((piece) => ({ name: nameOf(text, piece), from: piece.from, to: piece.to }));
}

/** The variable of `text` that has the place `at` inside it or at one of its ends. */
export function variableAt(text: string, at: number): Found | null {
  return variablesIn(text).find(({ from, to }) => from <= at && at <= to) ?? null;
}

/** A name that is being written after `{{`: what completes it goes from `from` to `to`. */
export type Started = { readonly from: number; readonly to: number; readonly typed: string };

/** The name that is being written where the cursor is. `after` is what follows the cursor: what is
 *  left of the name, and the braces that close it, are written over. */
export function startedAt(before: string, after: string): Started | null {
  const typed = /\{\{(\$[\w.:+-]*|[\w.-]*)$/.exec(before)?.[1];
  if (typed === undefined) return null;
  const ofIt = typed === "" ? /^(\$[\w.:+-]*|[\w.-]*)\}\}/ : typed.startsWith("$") ? /^[\w.:+-]*\}\}/ : /^[\w.-]*\}\}/;
  const rest = ofIt.exec(after)?.[0] ?? "";
  return { from: before.length - typed.length, to: before.length + rest.length, typed };
}

/** The most that a list shows at once: with more, writing narrows it. */
export const MOST = 50;

/** What of `all` has `typed`, first what starts with it. Each keeps its order. */
export function matching<T>(all: readonly T[], typed: string, textOf: (one: T) => string): T[] {
  const wanted = typed.toLowerCase();
  if (wanted === "") return [...all];
  const starts: T[] = [];
  const has: T[] = [];
  for (const one of all) {
    const at = textOf(one).toLowerCase().indexOf(wanted);
    if (at === 0) starts.push(one);
    else if (at > 0) has.push(one);
  }
  return [...starts, ...has];
}

/** What completes `typed`: with nothing written, the variables and then what can be made up, which
 *  is offered alone after a `$`. */
export function offered<V, M>(typed: string, variables: readonly V[], made: readonly M[]): readonly (V | M)[] {
  if (typed === "") return [...variables, ...made];
  return typed.startsWith("$") ? made : variables;
}

/** A name for the variable that `text`, what is selected, becomes: what it is called where it is,
 *  when that can be one. */
export function suggestedVariable(called: string): string {
  return called
    .normalize("NFD")
    .replaceAll(/\p{M}/gu, "")
    .replaceAll(/[^\w.-]+/g, "_")
    .replaceAll(/^_+|_+$/g, "")
    .toLowerCase();
}
