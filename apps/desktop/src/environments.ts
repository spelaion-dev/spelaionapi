// The person's environments, as the page shows and edits them. What is asked before a send, and
// what a secret is, are the core's to say: here is only a form over its file.
import type {
  EnvironmentItem_Serialize as EnvironmentItem,
  EnvironmentSaysItem_Serialize as EnvironmentSaysItem,
  EnvironmentsState_Serialize as EnvironmentsState,
  NewSecretItem,
  RenamedVariableItem,
  TlsItem_Serialize as TlsItem,
  ValueItem,
} from "./bindings";
import { teamOf } from "./tree.ts";

/** The one that is chosen. One that is not there any more, or does not load, is still the one:
 *  nothing is sent then, and never in another one. */
export type Chosen = { readonly kind: "none" } | { readonly kind: "gone"; readonly id: string } | { readonly kind: "one"; readonly environment: EnvironmentItem };

export function chosenOf(state: EnvironmentsState): Chosen {
  if (state.active === null) return { kind: "none" };
  const environment = state.environments.find(({ id }) => id === state.active);
  return environment === undefined ? { kind: "gone", id: state.active } : { kind: "one", environment };
}

/** The types that the environment `id` can have: those of the folder that it is in. */
export function typesOf(state: EnvironmentsState | null, id: string): EnvironmentsState["types"] {
  if (state === null) return [];
  const team = teamOf(id);
  return team === null ? state.types : (state.teams.find((one) => one.id === team)?.types ?? []);
}

/** The network profiles that the environment `id` can go through: the person's, and those of the
 *  folder that it is in. */
export function tunnelsOf(state: EnvironmentsState | null, id: string): EnvironmentsState["tunnels"] {
  if (state === null) return [];
  const team = teamOf(id);
  return team === null ? state.tunnels : (state.teams.find((one) => one.id === team)?.tunnels ?? []);
}

/** Where a variable's value is: in the file, in the keychain, with the person each time, or
 *  where a reference says. */
export type ValuePlace = "text" | "keychain" | "prompt" | "reference";

export const PLACES: readonly ValuePlace[] = ["text", "keychain", "prompt", "reference"];

export type VariableRow = {
  readonly id: number;
  readonly name: string;
  readonly place: ValuePlace;
  /** The text, or the reference. */
  readonly value: string;
  /** The secret that was typed for the keychain, not kept yet. */
  readonly secret: string;
  /** Its name in the file, when it was in the keychain there: its secret goes on with it. */
  readonly kept: string | null;
};

/** What the dialog of an environment has. */
export type EnvironmentForm = {
  readonly name: string;
  readonly description: string;
  readonly label: string;
  /** The network profile that it goes through; empty for none. */
  readonly tunnel: string;
  /** Whether its secrets go only to `hosts`. With none there, they go nowhere. */
  readonly limited: boolean;
  /** One in each line. */
  readonly hosts: string;
  /** The files of the authorities, one in each line. */
  readonly authorities: string;
  readonly clientCertificate: string;
  readonly clientKey: string;
  /** Where the password of that key is: never in the file, so never a text. */
  readonly keyPassword: VariableRow;
  readonly unverified: boolean;
  readonly variables: readonly VariableRow[];
  readonly nextRow: number;
};

function rowOf(id: number, name: string, { kind, value }: ValueItem): VariableRow {
  const row = { id, name, value: "", secret: "", kept: null };
  if (kind === "text") return { ...row, place: "text", value };
  switch (value.trim()) {
    case "keychain":
      return { ...row, place: "keychain", kept: name };
    case "prompt":
      return { ...row, place: "prompt" };
    default:
      return { ...row, place: "reference", value };
  }
}

export function formOf(says: EnvironmentSaysItem): EnvironmentForm {
  const variables = Object.entries(says.variables).map(([name, value], at) => rowOf(at, name, value));
  return {
    name: says.name ?? "",
    description: says.description ?? "",
    label: says.label ?? "",
    tunnel: says.tunnel ?? "",
    limited: says.hosts !== null,
    hosts: (says.hosts ?? []).join("\n"),
    authorities: (says.tls?.authorities ?? []).join("\n"),
    clientCertificate: says.tls?.clientCertificate ?? "",
    clientKey: says.tls?.clientKey ?? "",
    // With nothing said, it is asked for each time that the file has one.
    keyPassword: rowOf(0, "", { kind: "secret", value: says.tls?.clientKeyPassword ?? "prompt" }),
    unverified: says.tls?.verify === false,
    variables,
    nextRow: variables.length,
  };
}

/** Changes a row, or makes one of the blank one that the table ends with. */
export function withVariable(form: EnvironmentForm, id: number, change: Partial<Omit<VariableRow, "id" | "kept">>): EnvironmentForm {
  if (id !== form.nextRow) return { ...form, variables: form.variables.map((row) => (row.id === id ? { ...row, ...change } : row)) };
  const blank: VariableRow = { id, name: "", place: "text", value: "", secret: "", kept: null };
  return { ...form, variables: [...form.variables, { ...blank, ...change }], nextRow: id + 1 };
}

export function withoutVariable(form: EnvironmentForm, id: number): EnvironmentForm {
  return { ...form, variables: form.variables.filter((row) => row.id !== id) };
}

/** A row where nothing was left is none. */
const isWritten = ({ name, value, secret, place }: VariableRow) => name.trim() !== "" || value !== "" || secret !== "" || place !== "text";

/** Whether the secret of a row is in the keychain already, and nothing was typed to replace it. */
export function isKept({ place, kept, secret }: VariableRow): boolean {
  return place === "keychain" && kept !== null && secret === "";
}

/** Why the form is no environment yet: the file cannot say it, so the core would not know. */
export type FormProblem = { readonly kind: "noName" } | { readonly kind: "twice"; readonly name: string };

export function problemOf({ variables }: EnvironmentForm): FormProblem | null {
  const names = new Set<string>();
  for (const row of variables.filter(isWritten)) {
    const name = row.name.trim();
    if (name === "") return { kind: "noName" };
    // The system's keychain may ignore case: the core takes them for one too.
    const same = name.toLowerCase();
    if (names.has(same)) return { kind: "twice", name };
    names.add(same);
  }
  return null;
}

function valueOf({ place, value }: VariableRow): ValueItem {
  switch (place) {
    case "text":
      return { kind: "text", value };
    case "keychain":
    case "prompt":
      return { kind: "secret", value: place };
    case "reference":
      return { kind: "secret", value: value.trim() };
    default: {
      const unknown: never = place;
      return unknown;
    }
  }
}

/** A path that was chosen, as the file of a client certificate is written: `$` starts a variable. */
export const asWritten = (path: string) => path.replaceAll("$", "$$$$");

/** With the file of a client certificate. A `.pfx` has its key too, and takes it away when another file comes in its place. */
export function withCertificate(was: Pick<EnvironmentForm, "clientCertificate" | "clientKey">, file: string): Partial<EnvironmentForm> {
  if (/\.(pfx|p12)$/i.test(file)) return { clientCertificate: file, clientKey: file };
  const key = orNull(was.clientKey);
  const goes = key !== null && key === orNull(was.clientCertificate) && key !== file;
  return goes ? { clientCertificate: file, clientKey: "" } : { clientCertificate: file };
}

/** With one more file, in its line. */
export const withFile = (files: string, file: string) => (files.trim() === "" ? file : `${files.trimEnd()}\n${file}`);

const linesOf = (text: string) =>
  text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");

const isEmpty = ({ authorities, clientCertificate, clientKey, clientKeyPassword, verify }: TlsItem) =>
  authorities.length === 0 && clientCertificate === null && clientKey === null && clientKeyPassword === null && verify === null;

/** Whether there is a file that can have a password. */
export const hasClient = ({ clientCertificate, clientKey }: EnvironmentForm) => orNull(clientCertificate) !== null || orNull(clientKey) !== null;

/** Where the password is, as its file says it; one that it does not say goes on so. */
function keyPasswordOf(form: EnvironmentForm, was: TlsItem | null): string | null {
  if (!hasClient(form)) return null;
  const isSaid = (was?.clientKeyPassword ?? null) !== null;
  return form.keyPassword.place === "prompt" && !isSaid ? null : valueOf(form.keyPassword).value;
}

/** With nothing in it there is none, unless its file has it so. */
function tlsOf(form: EnvironmentForm, was: TlsItem | null): TlsItem | null {
  const said = was?.verify === false ? null : (was?.verify ?? null);
  const now: TlsItem = {
    authorities: linesOf(form.authorities),
    clientCertificate: orNull(form.clientCertificate),
    clientKey: orNull(form.clientKey),
    clientKeyPassword: keyPasswordOf(form, was),
    verify: form.unverified ? false : said,
  };
  return isEmpty(now) && (was === null || !isEmpty(was)) ? null : now;
}

const orNull = (text: string) => (text.trim() === "" ? null : text.trim());

/** What the core is asked to save, over what the file said (`was`). */
export function savedOf(
  form: EnvironmentForm,
  was: EnvironmentSaysItem,
): { readonly now: EnvironmentSaysItem; readonly typed: NewSecretItem[]; readonly renamed: RenamedVariableItem[]; /** What was typed for the keychain. */ readonly keyPassword: string | null } {
  const rows = form.variables.filter(isWritten).map((row) => ({ ...row, name: row.name.trim() }));
  const inKeychain = rows.filter(({ place }) => place === "keychain");
  return {
    now: {
      name: orNull(form.name),
      description: orNull(form.description),
      label: orNull(form.label),
      tunnel: orNull(form.tunnel),
      hosts: form.limited ? linesOf(form.hosts) : null,
      tls: tlsOf(form, was.tls),
      variables: Object.fromEntries(rows.map((row) => [row.name, valueOf(row)])),
    },
    typed: inKeychain.filter(({ secret }) => secret !== "").map(({ name, secret }) => ({ name, secret })),
    renamed: inKeychain.flatMap(({ name, kept }) => (kept === null || kept === name ? [] : [{ from: kept, to: name }])),
    keyPassword: hasClient(form) && form.keyPassword.place === "keychain" && form.keyPassword.secret !== "" ? form.keyPassword.secret : null,
  };
}
