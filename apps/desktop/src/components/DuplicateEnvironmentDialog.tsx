import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { SecretsToCopyItem } from "../bindings";
import { FormDialog } from "./RequestDialogs";

/** Asks for the name of the copy of an environment and, when that one has secrets, whether they go
 *  with it. They stay unless the person says so. */
export function DuplicateEnvironmentDialog({
  name: original,
  isTeams,
  secrets,
  onDuplicate,
  onCancel,
}: {
  name: string;
  /** Its file, and the copy's, are of a repository. */
  isTeams: boolean;
  /** The variables whose secret could go with the copy. */
  secrets: SecretsToCopyItem;
  /** Says why it could not be made, in words; `null` when it was. */
  onDuplicate: (name: string, withSecrets: boolean) => Promise<string | null>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [name, setName] = useState(() => t("tree.copyName", { name: original }));
  const [withSecrets, setWithSecrets] = useState(false);
  const { written } = secrets;
  const names = [...secrets.kept, ...written].sort();
  const helps = [`${id}-secrets-help`, ...(written.length > 0 ? [`${id}-written-help`] : [])];
  return (
    <FormDialog title={t("environment.duplicateTitle", { name: original })} confirm={t("environment.duplicateConfirm")} ready={name.trim() !== ""} onConfirm={() => onDuplicate(name, withSecrets)} onCancel={onCancel}>
      <div className="field">
        <label htmlFor={`${id}-name`}>{t("dialog.name")}</label>
        <input id={`${id}-name`} type="text" className="input" data-autofocus spellCheck={false} autoComplete="off" value={name} onFocus={(event) => event.target.select()} onChange={(event) => setName(event.target.value)} />
      </div>
      {names.length > 0 && (
        <div className="field">
          <div className="check-field">
            <input id={`${id}-secrets`} type="checkbox" className="checkbox" aria-describedby={helps.join(" ")} checked={withSecrets} onChange={(event) => setWithSecrets(event.target.checked)} />
            <label htmlFor={`${id}-secrets`}>{t("environment.copySecrets")}</label>
          </div>
          <p id={`${id}-secrets-help`} className="field-help">
            {t("environment.copySecretsHelp", { names: names.join(", ") })}
          </p>
          {written.length > 0 && (
            <p id={`${id}-written-help`} className="field-help">
              {t(isTeams ? "environment.copyWrittenInTeam" : "environment.copyWritten", { names: written.join(", ") })}
            </p>
          )}
        </div>
      )}
    </FormDialog>
  );
}
