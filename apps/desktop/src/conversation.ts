// What went and came by the network in a send, in the order that it is read: what is drawn and what
// is copied are both made from here. A secret is never here, only the place of each one, so no copy
// can have it.
import type { TFunction } from "i18next";
import { sizeText, utcText } from "./amounts.ts";
import type { CertificateItem_Serialize as CertificateItem, ConnectionItem_Serialize as ConnectionItem, ConversationItem_Serialize as ConversationItem, ExchangeItem_Serialize as ExchangeItem, HeadItem, ConversationPieceItem, SentBodyItem_Serialize as SentBodyItem } from "./bindings.ts";
import { wayText } from "./way.ts";

type Say = TFunction<"shell">;
type Pieces = readonly ConversationPieceItem[];

export type Fact = readonly [name: string, value: Pieces];

/** Something of an exchange, with what each of its lines starts with when it is copied, as `curl -v`
 *  does: `*` is told, `>` went and `<` came. */
export type Part =
  | { readonly kind: "facts"; readonly mark: "*"; readonly title: string; readonly facts: readonly Fact[] }
  | { readonly kind: "lines"; readonly mark: ">" | "<" | ""; readonly title: string; readonly lines: readonly Pieces[] }
  | { readonly kind: "note"; readonly mark: "*"; readonly text: string };

const said = (text: string): Pieces => [{ kind: "said", text }];

/** Each one after the other. */
function listed(all: readonly Pieces[]): Pieces {
  return all.flatMap((one, at) => (at === 0 ? one : [...said(", "), ...one]));
}

function connection(t: Say, language: string, to: Pieces, opened: ConnectionItem): Part[] {
  const { wasOpen, way, name, addresses, connected, tls, certificates } = opened;
  const facts: Fact[] = [[t("conversation.server"), to]];
  if (wasOpen) facts.push([t("conversation.opened"), said(t("conversation.wasOpen"))]);
  if (way !== null) facts.push([t("conversation.way"), said(wayText(t, way))]);
  if (name !== null) facts.push([t("conversation.addresses"), addresses.length === 0 ? said(t("conversation.none")) : listed(addresses)]);
  if (connected !== null) facts.push([t("conversation.connected"), connected]);
  if (tls !== null) {
    facts.push([t("conversation.tls"), said(tls.version)], [t("conversation.cipher"), said(tls.cipher)]);
    if (tls.protocol !== null) facts.push([t("conversation.protocol"), said(tls.protocol)]);
    facts.push([t("conversation.verified"), said(t(tls.isVerified ? "conversation.yes" : "conversation.no"))]);
  }
  return [{ kind: "facts", mark: "*", title: t("conversation.connection"), facts }, ...certificates.map((one, at) => certificate(t, language, one, at))];
}

function certificate(t: Say, language: string, { says, fingerprint }: CertificateItem, at: number): Part {
  const facts: Fact[] = [];
  if (says === null) facts.push([t("conversation.subject"), said(t("conversation.unreadable"))]);
  else {
    facts.push([t("conversation.subject"), says.subject]);
    if (says.names.length > 0) facts.push([t("conversation.names"), listed(says.names)]);
    facts.push([t("conversation.issuer"), says.issuer], [t("conversation.from"), said(utcText(says.from, language))], [t("conversation.until"), said(utcText(says.until, language))]);
  }
  facts.push([t("conversation.fingerprint"), said(fingerprint)]);
  return { kind: "facts", mark: "*", title: at === 0 ? t("conversation.certificate") : t("conversation.chain", { number: at + 1 }), facts };
}

function head(t: Say, mark: ">" | "<", { lines, isCut }: HeadItem): Part[] {
  const cut: Part[] = isCut ? [{ kind: "note", mark: "*", text: t("conversation.cut") }] : [];
  if (lines.length === 0) return [{ kind: "note", mark: "*", text: t(mark === ">" ? "conversation.nothingSent" : "conversation.nothingCame") }];
  return [{ kind: "lines", mark, title: t(mark === ">" ? "conversation.sent" : "conversation.came"), lines }, ...cut];
}

function body(t: Say, language: string, { text, isCut, length, isWhole }: SentBodyItem): Part[] {
  const size = sizeText(length, language);
  const parts: Part[] = [];
  if (text === null) parts.push({ kind: "note", mark: "*", text: t("conversation.notText", { size }) });
  else parts.push({ kind: "lines", mark: "", title: t("conversation.body"), lines: [text] });
  if (text !== null && isCut) parts.push({ kind: "note", mark: "*", text: t("conversation.bodyStart", { size }) });
  if (!isWhole) parts.push({ kind: "note", mark: "*", text: t("conversation.bodyUnfinished") });
  return parts;
}

/** All that there is to tell of a request and its answer. */
export function partsOf(t: Say, language: string, exchange: ExchangeItem): readonly Part[] {
  const { to, opened, sent, body: went, came } = exchange;
  return [...connection(t, language, to, opened), ...head(t, ">", sent), ...(went === null ? [] : body(t, language, went)), ...(sent.lines.length === 0 ? [] : head(t, "<", came))];
}

/** What is in the place of what is not told. */
export const HIDDEN = "***";

export function fileText(t: Say, language: string, bytes: number): string {
  return t("conversation.file", { size: sizeText(bytes, language) });
}

/** All of it as a text, to be sent to somebody. */
export function copyOf(t: Say, language: string, { exchanges }: ConversationItem): string {
  const plain = (pieces: Pieces) =>
    pieces
      .map((piece) => {
        switch (piece.kind) {
          case "said":
            return piece.text;
          case "hidden":
            return HIDDEN;
          case "file":
            return fileText(t, language, piece.bytes);
          default: {
            const unknown: never = piece;
            return unknown;
          }
        }
      })
      .join("");
  const written = (part: Part): string[] => {
    switch (part.kind) {
      case "facts":
        return [`* ${part.title}`, ...part.facts.map(([name, value]) => `*   ${name}: ${plain(value)}`)];
      case "lines":
        return part.mark === "" ? part.lines.map(plain) : [...part.lines.map((line) => `${part.mark} ${plain(line)}`), part.mark];
      case "note":
        return [`* ${part.text}`];
      default: {
        const unknown: never = part;
        return unknown;
      }
    }
  };
  return exchanges
    .map((exchange, at) => {
      const title = exchanges.length === 1 ? [] : [`* ${t("conversation.request", { number: at + 1, total: exchanges.length })}`];
      return `${[...title, ...partsOf(t, language, exchange).flatMap(written)].join("\n")}\n`;
    })
    .join("\n");
}
