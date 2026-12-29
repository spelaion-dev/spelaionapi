import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError_Serialize as CommandError, commands, type ConversationItem_Serialize as ConversationItem, type ConversationPieceItem } from "../bindings";
import { copyOf, fileText, HIDDEN, type Part, partsOf } from "../conversation";
import { errorText } from "../errorText";
import { Facts } from "./Facts";

type Read = { readonly kind: "reading" } | { readonly kind: "read"; readonly conversation: ConversationItem } | { readonly kind: "failed"; readonly error: CommandError };
type Copied = { readonly kind: "no" } | { readonly kind: "yes" } | { readonly kind: "failed"; readonly detail: string };

/** What went and came by the network in a send, with its secrets hidden. */
export function ConversationView({ send }: { send: number }) {
  const { t, i18n } = useTranslation("shell");
  const { language } = i18n;
  const [read, setRead] = useState<Read>({ kind: "reading" });
  const [copied, setCopied] = useState<Copied>({ kind: "no" });
  useEffect(() => {
    let gone = false;
    void commands.readConversation(send).then((result) => {
      if (!gone) setRead(result.status === "ok" ? { kind: "read", conversation: result.data } : { kind: "failed", error: result.error });
    });
    return () => {
      gone = true;
    };
  }, [send]);

  if (read.kind === "reading") return null;
  if (read.kind === "failed") {
    return (
      <p className="answer-problem" role="alert">
        {errorText(t, read.error)}
      </p>
    );
  }
  const { conversation } = read;
  const { exchanges } = conversation;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(copyOf(t, language, conversation));
      setCopied({ kind: "yes" });
    } catch (error) {
      setCopied({ kind: "failed", detail: String(error) });
    }
  };
  return (
    <div className="body-panel">
      <div className="body-bar">
        <button type="button" className="button" onClick={() => void copy()}>
          {t("conversation.copy")}
        </button>
        <p className="body-search-outcome" role="status">
          {copied.kind === "yes" ? t("conversation.copied") : copied.kind === "failed" ? t("conversation.notCopied", { detail: copied.detail }) : t("conversation.hidden")}
        </p>
      </div>
      <div className="answer-page" role="region" aria-label={t("conversation.label")} tabIndex={0}>
        {exchanges.map((exchange, at) => (
          // They never change places.
          <section key={at} className="said" aria-label={t("conversation.request", { number: at + 1, total: exchanges.length })}>
            {exchanges.length > 1 && <h3 className="said-request">{t("conversation.request", { number: at + 1, total: exchanges.length })}</h3>}
            {partsOf(t, language, exchange).map((part, at) => (
              <Told key={at} send={send} part={part} />
            ))}
          </section>
        ))}
      </div>
    </div>
  );
}

function Told({ send, part }: { send: number; part: Part }) {
  switch (part.kind) {
    case "facts":
      return (
        <>
          <h4 className="said-title">{part.title}</h4>
          <Facts facts={part.facts.map(([name, value]) => [name, <Pieces send={send} pieces={value} />])} />
        </>
      );
    case "lines":
      return (
        <>
          <h4 className="said-title">{part.title}</h4>
          <pre className="said-lines">
            {part.lines.map((line, at) => (
              <div key={at}>
                <Pieces send={send} pieces={line} />
              </div>
            ))}
          </pre>
        </>
      );
    case "note":
      return <p className="answer-note">{part.text}</p>;
    default: {
      const unknown: never = part;
      return unknown;
    }
  }
}

function Pieces({ send, pieces }: { send: number; pieces: readonly ConversationPieceItem[] }) {
  const { t, i18n } = useTranslation("shell");
  return pieces.map((piece, at) => {
    switch (piece.kind) {
      case "said":
        return <span key={at}>{piece.text}</span>;
      case "hidden":
        return <Hidden key={at} send={send} id={piece.id} name={piece.name} />;
      case "file":
        return (
          <span key={at} className="said-file">
            {fileText(t, i18n.language, piece.bytes)}
          </span>
        );
      default: {
        const unknown: never = piece;
        return unknown;
      }
    }
  });
}

/** Something that may be secret. The core has it, and gives this one when it is pressed; it goes
 *  from here when it is pressed again. */
function Hidden({ send, id, name }: { send: number; id: number; name: string }) {
  const { t } = useTranslation("shell");
  const [secret, setSecret] = useState<string | null>(null);
  const press = async () => {
    if (secret !== null) return setSecret(null);
    const result = await commands.readHidden(send, id);
    if (result.status === "ok") setSecret(result.data);
  };
  if (secret === null) {
    const label = name === "" ? t("conversation.show") : t("conversation.showNamed", { name });
    return (
      <button type="button" className="said-hidden" aria-label={label} title={label} onClick={() => void press()}>
        {HIDDEN}
      </button>
    );
  }
  return (
    <button type="button" className="said-hidden" data-shown title={t("conversation.hide")} onClick={() => void press()}>
      {secret}
    </button>
  );
}
