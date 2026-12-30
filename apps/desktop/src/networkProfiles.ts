// The network profiles, as the page edits them. A profile is a file of SpelaionDB and SpelaionSSH
// too: the core writes it, keeps its passwords and says what is wrong with it. Here is only a form
// over what it says, with the fields and the names of SpelaionSSH's.
import type {
  AuthMethodItem,
  NewPasswordItem,
  OtherWaysItem_Serialize as OtherWaysItem,
  ProfileSaysItem_Serialize as ProfileSaysItem,
  ProxyKindItem,
} from "./bindings";

/** Where a password is: with the person each time, in the keychain, or where a reference says. */
export type PasswordPlace = "prompt" | "keychain" | "reference";

export const PASSWORD_PLACES: readonly PasswordPlace[] = ["prompt", "keychain", "reference"];

export type PasswordForm = {
  readonly place: PasswordPlace;
  readonly reference: string;
  /** What was typed for the keychain, not kept yet. */
  readonly secret: string;
  /** What the file says of it, to be left as it is. */
  readonly written: string | null;
  /** The server that the one in the keychain is for. It goes to no other. */
  readonly keptFor: string | null;
};

export type AuthStep = { readonly method: AuthMethodItem; readonly on: boolean };

export type HopForm = {
  readonly id: number;
  readonly host: string;
  readonly port: string;
  readonly user: string;
  /** Every method, and the ones that are on are tried in this order. */
  readonly auth: readonly AuthStep[];
  readonly identityFile: string;
  readonly password: PasswordForm;
  /** The program that is the way to the first one. */
  readonly command: string;
};

export type ProxyForm = {
  readonly kind: ProxyKindItem;
  readonly host: string;
  readonly port: string;
  readonly user: string;
  readonly password: PasswordForm;
};

export type ProfileForm = {
  readonly name: string;
  readonly connectTimeout: string;
  readonly keepaliveInterval: string;
  readonly keepaliveCount: string;
  readonly proxy: ProxyForm | null;
  readonly hops: readonly HopForm[];
};

export const PROXY_KINDS: readonly ProxyKindItem[] = ["socks5", "socks4", "http"];

const METHODS: readonly AuthMethodItem[] = ["agent", "key", "password", "keyboardInteractive"];

const SSH_PORT = 22;

/** The port that a proxy of `kind` usually listens on. */
export function usualPort(kind: ProxyKindItem): number {
  switch (kind) {
    case "socks5":
    case "socks4":
      return 1080;
    case "http":
      return 8080;
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** Whether a proxy of `kind` takes a password: SOCKS4 has only a user. */
export const takesPassword = (kind: ProxyKindItem): boolean => kind !== "socks4";

const stepsOf = (on: readonly AuthMethodItem[]): AuthStep[] => [...on.map((method) => ({ method, on: true })), ...METHODS.filter((method) => !on.includes(method)).map((method) => ({ method, on: false }))];

/** Which server a password is for: the core tells them apart by the same. */
const serverOf = (of: HopForm | ProxyForm): string => ("kind" in of ? [of.kind, of.host.trim(), portOf(of), of.user.trim()] : [of.host.trim(), of.port.trim() || SSH_PORT, of.user.trim()]).join("\n");

const portOf = ({ kind, port }: ProxyForm): string => port.trim() || String(usualPort(kind));

/** Whether the password is in the keychain already, and goes on being the one of its server. */
export const isKept = (of: HopForm | ProxyForm, { place, secret, keptFor }: PasswordForm): boolean => place === "keychain" && secret === "" && keptFor === serverOf(of);

const NO_PASSWORD: PasswordForm = { place: "prompt", reference: "", secret: "", written: null, keptFor: null };

function passwordOf(written: string | null): PasswordForm {
  const password = { ...NO_PASSWORD, written };
  switch (written?.trim()) {
    case undefined:
    case "prompt":
      return password;
    case "keychain":
      return { ...password, place: "keychain" };
    default:
      return { ...password, place: "reference", reference: written ?? "" };
  }
}

function kept<Of extends HopForm | ProxyForm>(of: Of): Of {
  return of.password.place === "keychain" ? { ...of, password: { ...of.password, keptFor: serverOf(of) } } : of;
}

let nextHop = 0;

/** As the files read one that says no method: with the SSH agent. */
export const newHop = (): HopForm => ({ id: nextHop++, host: "", port: "", user: "", auth: stepsOf(["agent"]), identityFile: "", password: NO_PASSWORD, command: "" });

export const newForm = (): ProfileForm => ({ name: "", connectTimeout: "", keepaliveInterval: "", keepaliveCount: "", proxy: null, hops: [newHop()] });

const NEW_PROXY: ProxyForm = { kind: "socks5", host: "", port: "", user: "", password: NO_PASSWORD };

/** Changes the proxy, or puts one there. */
export const withProxy = (form: ProfileForm, change: Partial<ProxyForm>): ProfileForm => ({ ...form, proxy: { ...(form.proxy ?? NEW_PROXY), ...change } });

const shown = (value: number | null) => (value === null ? "" : String(value));

export function formOf(says: ProfileSaysItem, name = ""): ProfileForm {
  return {
    name,
    connectTimeout: shown(says.connectTimeout),
    keepaliveInterval: shown(says.keepaliveInterval),
    keepaliveCount: shown(says.keepaliveCount),
    proxy: says.proxy && kept<ProxyForm>({ kind: says.proxy.kind, host: says.proxy.host, port: String(says.proxy.port), user: says.proxy.user ?? "", password: passwordOf(says.proxy.password) }),
    hops: says.hops.map((hop) =>
      kept<HopForm>({
        id: nextHop++,
        host: hop.host,
        port: shown(hop.port),
        user: hop.user,
        auth: stepsOf(hop.auth),
        identityFile: hop.identityFile ?? "",
        password: passwordOf(hop.password),
        command: hop.command ?? "",
      }),
    ),
  };
}

/** The list with the one at `from` a place up or down; the same one when there is no such place. */
export function moved<One>(all: readonly One[], from: number, by: -1 | 1): readonly One[] {
  const [one, other] = [all[from], all[from + by]];
  if (one === undefined || other === undefined) return all;
  return all.map((now, at) => (at === from ? other : at === from + by ? one : now));
}

/** The first field to change before it can be saved: the profile's, or the one of a hop, from 0. */
export type ProfileProblem =
  | { readonly field: "name" | "connectTimeout" | "keepaliveInterval" | "keepaliveCount" | "proxyHost" | "proxyPort" | "proxyUser" | "proxyPassword" | "hops" }
  | { readonly field: "hopHost" | "hopPort" | "hopUser" | "hopAuth" | "hopPassword"; readonly hop: number };

/** The core's: what every product and every system can read. */
const NAME = /^[\w-][\w.-]*(?:\/[\w-][\w.-]*)*$/;

const canBeNamed = (name: string) => NAME.test(name) && !name.split("/").some((part) => part.endsWith("."));

const LIMITS = [
  ["connectTimeout", 1, 600],
  ["keepaliveInterval", 0, 86400],
  ["keepaliveCount", 0, 1000],
] as const;

/** Whether nothing is written, or a whole number that is not out of the two. */
function isNumber(text: string, from: number, to: number): boolean {
  const written = text.trim();
  return written === "" || (/^\d+$/.test(written) && Number(written) >= from && Number(written) <= to);
}

const isPort = (text: string) => isNumber(text, 1, 65535);
const isBlank = (text: string) => text.trim() === "";
const saysNowhere = ({ place, reference }: PasswordForm) => place === "reference" && isBlank(reference);

/** `other`: what of its file is only read here; `null` for a new one, whose name is written now. */
export function problemOf(form: ProfileForm, other: OtherWaysItem | null): ProfileProblem | null {
  if (other === null && !canBeNamed(form.name.trim())) return { field: "name" };
  if (form.proxy !== null) {
    if (isBlank(form.proxy.host)) return { field: "proxyHost" };
    if (!isPort(form.proxy.port)) return { field: "proxyPort" };
    if (takesPassword(form.proxy.kind) && form.proxy.password.place !== "prompt") {
      // The files have no password of nobody.
      if (isBlank(form.proxy.user)) return { field: "proxyUser" };
      if (saysNowhere(form.proxy.password)) return { field: "proxyPassword" };
    }
  }
  if (form.proxy === null && form.hops.length === 0 && (other === null || (other.before === null && !other.ssm))) return { field: "hops" };
  for (const [hop, { host, port, user, auth, password }] of form.hops.entries()) {
    if (isBlank(host)) return { field: "hopHost", hop };
    if (!isPort(port)) return { field: "hopPort", hop };
    if (isBlank(user)) return { field: "hopUser", hop };
    if (!auth.some(({ on }) => on)) return { field: "hopAuth", hop };
    if (saysNowhere(password)) return { field: "hopPassword", hop };
  }
  for (const [field, from, to] of LIMITS) if (!isNumber(form[field], from, to)) return { field };
  return null;
}

/** What a field has, or nothing. A text that is not changed stays letter by letter. */
const said = (text: string): string | null => (isBlank(text) ? null : text.trim());
const number = (text: string): number | null => (isBlank(text) ? null : Number(text));

function referenceOf({ place, reference, written }: PasswordForm): string | null {
  switch (place) {
    case "prompt":
      return written?.trim() === "prompt" ? written : null;
    case "keychain":
      return written?.trim() === "keychain" ? written : "keychain";
    case "reference":
      return reference === written ? written : reference.trim();
    default: {
      const unknown: never = place;
      return unknown;
    }
  }
}

/** What the core has to write, and the passwords that go to the keychain. */
export function savedOf({ proxy, hops, ...form }: ProfileForm): { readonly says: ProfileSaysItem; readonly passwords: NewPasswordItem[] } {
  const passwords: NewPasswordItem[] = [];
  const password = (hop: number | null, form: PasswordForm) => {
    if (form.place === "keychain" && form.secret !== "") passwords.push({ hop, secret: form.secret });
    return referenceOf(form);
  };
  const says: ProfileSaysItem = {
    connectTimeout: number(form.connectTimeout),
    keepaliveInterval: number(form.keepaliveInterval),
    keepaliveCount: number(form.keepaliveCount),
    proxy: proxy && {
      kind: proxy.kind,
      host: proxy.host.trim(),
      port: Number(portOf(proxy)),
      user: said(proxy.user),
      password: takesPassword(proxy.kind) ? password(null, proxy.password) : null,
    },
    hops: hops.map((hop, at) => ({
      host: hop.host.trim(),
      port: number(hop.port),
      user: hop.user.trim(),
      auth: hop.auth.filter(({ on }) => on).map(({ method }) => method),
      identityFile: said(hop.identityFile),
      password: password(at, hop.password),
      command: at === 0 && proxy === null ? said(hop.command) : null,
    })),
  };
  return { says, passwords };
}
