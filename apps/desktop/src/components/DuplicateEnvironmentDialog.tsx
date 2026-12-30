import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { FormDialog } from "./RequestDialogs";

/** Asks for the name of the copy of an environment and, when that one has secrets, whether they go
 *  with it. They stay unless the person says so. */
export function DuplicateEnvironmentDialog({
  name: original,
  secrets,
  onDuplicate,
  onCancel,
}: {
  name: string;
  /** The variables whose secret could go with the copy. */
  secrets: readonly string[];
  /** Says why it could not be made, in words; `null` when it was. */
  onDuplicate: (name: string, withSecrets: boolean) => Promise<string | null>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [name, setName] = useState(() => t("tree.copyName", { name: original }));
  const [withSecrets, setWithSecrets] = useState(false);
  return (
    <FormDialog title={t("environment.duplicateTitle", { name: original })} confirm={t("environment.duplicateConfirm")} ready={name.trim() !== ""} onConfirm={() => onDuplicate(name, withSecrets)} onCancel={onCancel}>
      <div className="field">
        <label htmlFor={`${id}-name`}>{t("dialog.name")}</label>
        <input id={`${id}-name`} type="text" className="input" data-autofocus spellCheck={false} autoComplete="off" value={name} onFocus={(event) => event.target.select()} onChange={(event) => setName(event.target.value)} />
      </div>
      {secrets.length > 0 && (
        <div className="field">
          <div className="check-field">
            <input id={`${id}-secrets`} type="checkbox" className="checkbox" aria-describedby={`${id}-secrets-help`} checked={withSecrets} onChange={(event) => setWithSecrets(event.target.checked)} />
            <label htmlFor={`${id}-secrets`}>{t("environment.copySecrets")}</label>
          </div>
          <p id={`${id}-secrets-help`} className="field-help">
            {t("environment.copySecretsHelp", { names: secrets.join(", ") })}
          </p>
        </div>
      )}
    </FormDialog>
  );
}
