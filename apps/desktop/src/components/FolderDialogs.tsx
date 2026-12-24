import { useState } from "react";
import { useTranslation } from "react-i18next";
import { sizeText } from "../amounts";
import type { ChangeItem_Serialize as ChangeItem, ReviewItem_Serialize as ReviewItem, SaidItem } from "../bindings";
import { changeKind } from "../reviews";
import { Dialog } from "./Dialog";
import { FileField } from "./FileField";
import { Icon } from "./Icons";
import { FormDialog } from "./RequestDialogs";

/** Asks for the repository whose team's folder is opened: written, or chosen in the system's own
 *  dialog. */
export function OpenFolderDialog({
  onChoose,
  onOpen,
  onCancel,
}: {
  /** The folder chosen; `null` when none was. */
  onChoose: () => Promise<string | null>;
  onOpen: (path: string) => Promise<string | null>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const [path, setPath] = useState("");
  const choose = async () => {
    const chosen = await onChoose();
    if (chosen !== null) setPath(chosen);
  };
  return (
    <FormDialog title={t("folders.openTitle")} description={t("folders.openText")} size="md" confirm={t("folders.open")} ready={path.trim() !== ""} onConfirm={() => onOpen(path)} onCancel={onCancel}>
      <div className="field">
        <span className="field-label">{t("folders.repository")}</span>
        <FileField label={t("folders.repository")} choose={t("folders.choose")} button={t("folders.chooseFolder")} value={path} onChange={setPath} onChoose={() => void choose()} />
      </div>
    </FormDialog>
  );
}

function Said({ said }: { said: SaidItem | null }) {
  const { t, i18n } = useTranslation("shell");
  if (said === null) return <span className="review-none">{t("folders.notThere")}</span>;
  switch (said.kind) {
    case "text":
    case "withSecrets":
      return <span className="review-text">{said.text}</span>;
    case "bytes":
      return <span className="review-none">{t("folders.bytes", { size: sizeText(said.bytes, i18n.language) })}</span>;
    case "nothing":
      return <span className="review-none">{t("folders.nothing")}</span>;
    default: {
      const unknown: never = said;
      return unknown;
    }
  }
}

function Changes({ item, changes }: { item: string; changes: readonly ChangeItem[] }) {
  const { t } = useTranslation("shell");
  const kind = changeKind(changes);
  const hides = changes.some(({ before, after }) => before?.kind === "withSecrets" || after?.kind === "withSecrets");
  return (
    <section className="review-item" aria-label={item}>
      <h3 className="review-name">
        <span className="review-text">{item}</span>
        <span className="review-kind">{t(`folders.kinds.${kind}`)}</span>
      </h3>
      <table className="review-changes">
        <colgroup>
          <col className="review-field" />
        </colgroup>
        <thead className="visually-hidden">
          <tr>
            <th scope="col">{t("folders.field")}</th>
            {kind !== "new" && <th scope="col">{t("folders.before")}</th>}
            {kind !== "gone" && <th scope="col">{t("folders.after")}</th>}
          </tr>
        </thead>
        <tbody>
          {changes.map(({ field, before, after }) => (
            <tr key={field}>
              <th scope="row">{field === "" ? t("folders.whole") : field}</th>
              {kind !== "new" && (
                <td className="review-before">
                  <Said said={before} />
                </td>
              )}
              {kind !== "gone" && (
                <td className="review-after">
                  <Said said={after} />
                </td>
              )}
            </tr>
          ))}
        </tbody>
      </table>
      {hides && <p className="field-help">{t("folders.hides")}</p>}
    </section>
  );
}

/** What of a team's folder is not as the person trusted it, all of it in sight. A yes is to what
 *  is shown here, and to nothing else; the focus is on the way out, which trusts nothing. */
export function ReviewDialog({
  review,
  onTrust,
  onCancel,
}: {
  review: ReviewItem;
  /** Says why it could not, in words. */
  onTrust: () => Promise<string | null>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const trust = async () => {
    setBusy(true);
    setFailure(await onTrust());
    setBusy(false);
  };
  const { isAsTrusted, isNew, items, folder } = review;
  return (
    <Dialog
      title={t("folders.reviewTitle")}
      description={folder}
      size="lg"
      onCancel={onCancel}
      onKeyDown={(event) => {
        // The Enter that asked for the send is still held: it answers nothing.
        if (event.key === "Enter" && event.repeat) event.preventDefault();
      }}
    >
      <p className="dialog-text">{isAsTrusted ? t("folders.asTrusted") : t(isNew ? "folders.newText" : "folders.changedText")}</p>
      {items.map(({ item, changes }) => (
        <Changes key={item} item={item} changes={changes} />
      ))}
      {failure !== null && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {isAsTrusted ? t("dialog.close") : t("folders.notNow")}
        </button>
        {!isAsTrusted && (
          <button type="button" className="button button-primary" disabled={busy} onClick={() => void trust()}>
            {t("folders.trust")}
          </button>
        )}
      </div>
    </Dialog>
  );
}
