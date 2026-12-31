import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { sizeText } from "../amounts";
import { commands, type CommandError_Serialize as CommandError, type DraftItem, type HeaderFromItem, type HeaderShownItem_Serialize as HeaderShownItem, type PieceItem_Serialize as PieceItem, type PreviewItem_Serialize as PreviewItem } from "../bindings";
import { errorText } from "../errorText";
import type { Environments } from "../useEnvironments";
import { Page } from "./AnswerPanel";

/** How long the person stops writing before the core is asked again, in milliseconds. */
const WAIT = 200;

type Seen = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly preview: PreviewItem };

type Asked = {
  readonly draft: DraftItem;
  readonly environments: Environments;
  /** Where its send is: an answer can leave cookies, which the next one has. */
  readonly after: string;
};

/** What the request would be sent as. The core says it: nothing goes out, and it has no secret. */
function usePreview({ draft, environments, after }: Asked): Seen {
  const [seen, setSeen] = useState<Seen>({ kind: "asking" });
  const asked = JSON.stringify(draft);
  useEffect(() => {
    let isLast = true;
    const timer = setTimeout(() => {
      void commands.previewRequest(JSON.parse(asked) as DraftItem).then((result) => {
        if (isLast) setSeen(result.status === "ok" ? { kind: "known", preview: result.data } : { kind: "failed", error: result.error });
      });
    }, WAIT);
    return () => {
      isLast = false;
      clearTimeout(timer);
    };
  }, [asked, environments, after]);
  return seen;
}

function Piece({ piece }: { piece: PieceItem }) {
  const { t, i18n } = useTranslation("shell");
  switch (piece.kind) {
    case "text":
      return piece.text;
    case "variable":
      return <span className="variable-note">{`{{${piece.name}}}`}</span>;
    case "hidden":
      return <span className="variable-note">{t("preview.hidden")}</span>;
    case "whenSent":
      return <span className="variable-note">{t("preview.whenSent")}</span>;
    case "file":
      return (
        <span className="variable-note">
          {piece.length === null ? t("preview.fileElsewhere", { file: piece.path }) : t("preview.file", { file: piece.path, size: sizeText(piece.length, i18n.language) })}
        </span>
      );
    default: {
      const unknown: never = piece;
      return unknown;
    }
  }
}

function Pieces({ pieces }: { pieces: readonly PieceItem[] }) {
  // They never change places, and two can say the same.
  return pieces.map((piece, at) => <Piece key={at} piece={piece} />);
}

function From({ from }: { from: HeaderFromItem }) {
  const { t } = useTranslation("shell");
  switch (from.kind) {
    case "request":
    case "body":
    case "cookies":
    case "app":
      return t(`preview.from.${from.kind}`);
    case "folder":
      return t("preview.from.folder", { folder: from.folder });
    case "auth":
      return from.folder === null ? t("preview.from.auth") : t("preview.from.authOf", { folder: from.folder });
    default: {
      const unknown: never = from;
      return unknown;
    }
  }
}

function HeadersShown({ caption, headers }: { caption: string; headers: readonly HeaderShownItem[] }) {
  const { t } = useTranslation("shell");
  return (
    <table className="rows">
      <caption className="rows-caption">{caption}</caption>
      <thead>
        <tr>
          <th scope="col" className="rows-type">
            {t("rows.name")}
          </th>
          <th scope="col">{t("rows.value")}</th>
          <th scope="col" className="rows-type">
            {t("preview.givenBy")}
          </th>
        </tr>
      </thead>
      <tbody>
        {headers.map(({ name, value, from }, at) => (
          // A name can come more than once.
          <tr key={at}>
            <th scope="row" className="rows-fixed">
              {name}
            </th>
            <td className="rows-fixed">
              <Pieces pieces={value} />
            </td>
            <td className="rows-fixed">
              <span className="variable-note">
                <From from={from} />
              </span>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** The headers that go with the ones written in the request, and who gives each. While it cannot
 *  be sent there is nothing here: the preview says why. */
export function HeadersGiven(asked: Asked) {
  const { t } = useTranslation("shell");
  const seen = usePreview(asked);
  if (seen.kind !== "known") return null;
  return <HeadersShown caption={t("preview.also")} headers={seen.preview.headers.filter(({ from }) => from.kind !== "request")} />;
}

/** The address, the headers and the body that would be sent. */
export function RequestPreview(asked: Asked) {
  const { t } = useTranslation("shell");
  const seen = usePreview(asked);
  switch (seen.kind) {
    case "asking":
      return <div className="request-section" />;
    case "failed":
      return (
        <p className="field-error request-refused" role="alert">
          {errorText(t, seen.error)}
        </p>
      );
    case "known": {
      const { method, address, headers, body, asks } = seen.preview;
      return (
        <Page label={t("request.preview")}>
          {asks !== null && <p className="preview-asks">{asks.kind === "always" ? t("preview.asks", { why: t(`ask.why.${asks.why}`, { method, to: asks.to }) }) : t("preview.asksIfMutation")}</p>}
          <table className="rows">
            <caption className="rows-caption">{t("request.address")}</caption>
            <tbody>
              <tr>
                <th scope="row" className="rows-fixed rows-type">
                  {method}
                </th>
                <td className="rows-fixed">
                  <Pieces pieces={address} />
                </td>
              </tr>
            </tbody>
          </table>
          <HeadersShown caption={t("request.headers")} headers={headers} />
          <p className="rows-caption preview-caption">{t("request.body")}</p>
          {body.length === 0 ? (
            <p className="preview-body">
              <span className="variable-note">{t("preview.noBody")}</span>
            </p>
          ) : (
            <pre className="preview-body">
              <Pieces pieces={body} />
            </pre>
          )}
        </Page>
      );
    }
    default: {
      const unknown: never = seen;
      return unknown;
    }
  }
}
