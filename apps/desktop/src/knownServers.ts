// What Settings shows of the SSH servers that are known: which lines go in which part, and the
// search over them. After SpelaionSSH's (`knownHosts.ts`). The core reads and changes the files.
import type { KnownServerItem, KnownServersItem } from "./bindings";

/** A line, with the file that it is in. */
export type PlacedServer = { readonly file: string; readonly server: KnownServerItem };

export type ServersPage = {
  /** The keys of the app's own file, and what is not known what it says. They can be taken out. */
  readonly accepted: readonly KnownServerItem[];
  /** The authorities of the app's own file, which can too. */
  readonly authorities: readonly KnownServerItem[];
  /** The revoked keys of both files. None can: its server would be taken again. */
  readonly revoked: readonly PlacedServer[];
  /** What else the person's own file has, which is never written. */
  readonly persons: readonly KnownServerItem[];
};

/** Whether every word of `query` is in what `server` shows. */
export function matches({ hosts, algorithm, fingerprint, text }: KnownServerItem, query: string): boolean {
  const all = [hosts, algorithm, fingerprint, text].join(" ").toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) => all.includes(word));
}

export function pageOf({ app, persons }: KnownServersItem, query: string): ServersPage {
  const own = app.lines.filter((server) => matches(server, query));
  const theirs = persons?.lines.filter((server) => matches(server, query)) ?? [];
  const revoked = (file: string, lines: readonly KnownServerItem[]) => lines.filter(({ kind }) => kind === "revoked").map((server) => ({ file, server }));
  return {
    accepted: own.filter(({ kind }) => kind === "key" || kind === "unknown"),
    authorities: own.filter(({ kind }) => kind === "certAuthority"),
    revoked: [...revoked(app.file, own), ...revoked(persons?.file ?? "", theirs)],
    persons: theirs.filter(({ kind }) => kind !== "revoked"),
  };
}
