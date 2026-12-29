import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { isVariableName, suggestedVariable } from "../variables";
import type { Selected } from "../variableTarget";
import { FormDialog } from "./RequestDialogs";

/** Where the value of a variable that is made of a text can go. */
export type NewPlace = "text" | "keychain";
const NEW_PLACES = ["text", "keychain"] as const satisfies readonly NewPlace[];

/** Makes a text that is selected in a request a variable of the environment that is chosen. */
export function MakeVariableDialog({
  selected,
  environment,
  taken,
  onMake,
  onCancel,
}: {
  selected: Selected;
  environment: string;
  /** The names that it has. */
  taken: readonly string[];
  /** Says why it could not, in words; `null` when it is done. */
  onMake: (name: string, place: NewPlace) => Promise<string | null>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const isFree = (name: string) => !taken.some((one) => one.toLowerCase() === name.toLowerCase());
  const [name, setName] = useState(() => {
    const suggested = suggestedVariable(selected.called);
    return isFree(suggested) ? suggested : "";
  });
  const [place, setPlace] = useState<NewPlace>(selected.isSecret ? "keychain" : "text");
  const wrong = name === "" ? null : !isVariableName(name) ? t("variables.badName") : isFree(name) ? null : t("variables.exists", { name });
  return (
    <FormDialog
      title={t("variables.makeTitle")}
      description={t("variables.makeText", { environment })}
      confirm={t("variables.makeConfirm")}
      ready={name !== "" && wrong === null}
      onConfirm={() => onMake(name, place)}
      onCancel={onCancel}
    >
      <div className="field">
        <label htmlFor={`${id}-name`}>{t("dialog.name")}</label>
        <input
          id={`${id}-name`}
          type="text"
          className="input input-code"
          data-autofocus
          aria-invalid={wrong !== null}
          aria-describedby={wrong === null ? undefined : `${id}-wrong`}
          spellCheck={false}
          autoComplete="off"
          value={name}
          onFocus={(event) => event.target.select()}
          onChange={(event) => setName(event.target.value)}
        />
        {wrong !== null && (
          <p id={`${id}-wrong`} className="field-error" role="alert">
            {wrong}
          </p>
        )}
      </div>
      <div className="field">
        <label htmlFor={`${id}-place`}>{t("environment.place")}</label>
        <select id={`${id}-place`} className="input" value={place} onChange={(event) => setPlace(NEW_PLACES.find((one) => one === event.target.value) ?? "text")}>
          {NEW_PLACES.map((one) => (
            <option key={one} value={one}>
              {t(`environment.places.${one}`)}
            </option>
          ))}
        </select>
      </div>
      {!selected.isSecret && (
        <div className="field">
          <span className="field-label">{t("rows.value")}</span>
          <pre className="variable-card-worth">{selected.text}</pre>
        </div>
      )}
    </FormDialog>
  );
}
