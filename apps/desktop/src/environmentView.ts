// How the variables of environments are looked for, put in order and seen beside each other. It is
// only how they are seen: nothing here changes a form, and so neither a file.
import type { EnvironmentColumnItem_Serialize as EnvironmentColumnItem, EnvironmentItem_Serialize as EnvironmentItem, EnvironmentSaysItem_Serialize as EnvironmentSaysItem, EnvironmentsState_Serialize as EnvironmentsState } from "./bindings";
import { type EnvironmentForm, PLACES, type VariableRow } from "./environments.ts";
import { teamOf } from "./tree.ts";

export type SortedBy = "name" | "place";
export type Sort = { readonly by: SortedBy; readonly descending: boolean };

/** The rows that are seen, in their order. They are chosen when the person looks for something or
 *  presses a column, and not as they write: a row would go from under their hands. */
export type VariablesView = {
  readonly query: string;
  readonly sort: Sort | null;
  /** By their `id`. */
  readonly rows: readonly number[];
  /** What was written from then on is seen too, after them. */
  readonly next: number;
};

const words = (query: string) => query.toLocaleLowerCase().split(/\s+/).filter((word) => word !== "");

/** Whether every word is in its name or in what its file says. What was typed for the keychain is
 *  never looked at. One with no name is always there: it is what keeps the rest from being saved. */
function isFound({ name, place, value }: VariableRow, looked: readonly string[]): boolean {
  if (name.trim() === "") return true;
  const says = `${name} ${place === "text" || place === "reference" || place === "keyFile" ? value : ""}`.toLocaleLowerCase();
  return looked.every((word) => says.includes(word));
}

const byName = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** The names of the variables, in the order that people read them. */
export const inOrder = (names: Iterable<string>) => [...names].sort((one, other) => byName.compare(one, other) || (one < other ? -1 : 1));

function compare({ by, descending }: Sort, one: VariableRow, other: VariableRow): number {
  const name = byName.compare(one.name, other.name);
  switch (by) {
    case "name":
      return descending ? -name : name;
    case "place": {
      const place = PLACES.indexOf(one.place) - PLACES.indexOf(other.place);
      return (descending ? -place : place) || name;
    }
    default: {
      const unknown: never = by;
      return unknown;
    }
  }
}

export function viewOf(form: EnvironmentForm, query: string, sort: Sort | null): VariablesView {
  const looked = words(query);
  const found = form.variables.filter((row) => isFound(row, looked));
  const rows = sort === null ? found : [...found].sort((one, other) => compare(sort, one, other));
  return { query, sort, rows: rows.map(({ id }) => id), next: form.nextRow };
}

/** The rows of `form` that are seen, as they are now. */
export function seenIn(form: EnvironmentForm, view: VariablesView): readonly VariableRow[] {
  const rows = new Map(form.variables.map((row) => [row.id, row]));
  return [...view.rows.flatMap((id) => rows.get(id) ?? []), ...form.variables.filter(({ id }) => id >= view.next)];
}

/** A column that is pressed sorts by it, then the other way round, and then as they came. */
export function sortedBy(by: SortedBy, sort: Sort | null): Sort | null {
  if (sort?.by !== by) return { by, descending: false };
  return sort.descending ? null : { by, descending: true };
}

/** The variables of an environment whose own place in the keychain has nothing. */
export function missingIn(says: EnvironmentSaysItem, column: EnvironmentColumnItem | undefined): readonly string[] {
  if (column === undefined) return [];
  return Object.entries(says.variables)
    .filter(([name, { kind, value }]) => kind === "secret" && value.trim() === "keychain" && column.cells[name]?.kind === "missing")
    .map(([name]) => name);
}

/** Whether there are two to be seen beside each other. */
export const canCompare = ({ environments }: Pick<EnvironmentsState, "environments">) => environments.filter(({ problem }) => problem === null).length > 1;

/** The environments that are seen first: those of the folder that the chosen one is in. */
export function firstBeside(environments: readonly EnvironmentItem[], chosen: string | null): ReadonlySet<string> {
  const team = chosen === null ? null : teamOf(chosen);
  const together = environments.filter(({ id, problem }) => problem === null && teamOf(id) === team);
  const first = together.length > 1 ? together : environments.filter(({ problem }) => problem === null);
  return new Set(first.map(({ id }) => id));
}

type Cell = EnvironmentColumnItem["cells"][string];

/** Whether an environment has nothing to send for a variable: it is not in its file, its secret is
 *  nowhere, or what it needs from the person has no value. */
export function isLacking(cell: Cell | undefined): boolean {
  return cell === undefined || cell.kind === "missing" || (cell.kind === "worth" && cell.worth.kind === "missing");
}

export type SideBySide = { readonly name: string; readonly cells: readonly (Cell | undefined)[]; readonly lacking: boolean };

/** A row for each variable of any of them, with what each column has for it. */
export function sideBySide(columns: readonly EnvironmentColumnItem[]): readonly SideBySide[] {
  const names = new Set(columns.flatMap(({ cells }) => Object.keys(cells)));
  return inOrder(names).map((name) => {
    // `constructor` can be the name of one.
    const cells = columns.map((column) => (Object.hasOwn(column.cells, name) ? column.cells[name] : undefined));
    return { name, cells, lacking: cells.some(isLacking) };
  });
}
