import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { EnvironmentSaysItem_Serialize as EnvironmentSaysItem, EnvironmentTypeItem_Serialize as EnvironmentTypeItem } from "../bindings";
import { type EnvironmentForm, formOf, isKept, PLACES, problemOf, type VariableRow, withoutVariable, withVariable } from "../environments";
import { typeName } from "../environmentTexts";
import { Icon } from "./Icons";
import { FormDialog } from "./RequestDialogs";

/** No type has an empty id. */
const NONE = "";

/** The value of a variable, or what stands for it: a secret is never shown, and only what was
 *  typed now is in the page. */
function ValueField({ row, place, onChange }: { row: number; place: VariableRow; onChange: (change: Partial<Pick<VariableRow, "value" | "secret">>) => void }) {
  const { t } = useTranslation("shell");
  const label = t("environment.valueOf", { row });
  switch (place.place) {
    case "text":
    case "reference":
      return (
        <input
          type="text"
          className="rows-field"
          aria-label={label}
          placeholder={place.place === "reference" ? t("environment.referenceExample") : undefined}
          spellCheck={false}
          autoComplete="off"
          value={place.value}
          onChange={(event) => onChange({ value: event.target.value })}
        />
      );
    case "keychain":
      return (
        <input
          type="password"
          className="rows-field"
          aria-label={label}
          placeholder={t(isKept(place) ? "environment.kept" : "environment.askedFirst")}
          spellCheck={false}
          autoComplete="off"
          value={place.secret}
          onChange={(event) => onChange({ secret: event.target.value })}
        />
      );
    case "prompt":
      return <span className="variable-note rows-note">{t("environment.asked")}</span>;
    default: {
      const unknown: never = place.place;
      return unknown;
    }
  }
}

function VariablesTable({ form, onChange }: { form: EnvironmentForm; onChange: (change: (now: EnvironmentForm) => EnvironmentForm) => void }) {
  const { t } = useTranslation("shell");
  const blank: VariableRow = { id: form.nextRow, name: "", place: "text", value: "", secret: "", kept: null };
  return (
    <table className="rows rows-framed">
      <caption className="visually-hidden">{t("environment.variables")}</caption>
      <thead>
        <tr>
          <th scope="col" className="rows-name">
            {t("rows.name")}
          </th>
          <th scope="col" className="rows-place">
            {t("environment.place")}
          </th>
          <th scope="col">{t("rows.value")}</th>
          <th scope="col" className="rows-tool">
            <span className="visually-hidden">{t("rows.remove")}</span>
          </th>
        </tr>
      </thead>
      <tbody>
        {[...form.variables, blank].map((one, at) => {
          const row = at + 1;
          const write = (change: Parameters<typeof withVariable>[2]) => onChange((now) => withVariable(now, one.id, change));
          return (
            <tr key={one.id}>
              <td>
                <input
                  type="text"
                  className="rows-field rows-field-name"
                  aria-label={t("environment.nameOf", { row })}
                  spellCheck={false}
                  autoComplete="off"
                  value={one.name}
                  onChange={(event) => write({ name: event.target.value })}
                />
              </td>
              <td>
                <select className="rows-field" aria-label={t("environment.placeOf", { row })} value={one.place} onChange={(event) => write({ place: PLACES.find((place) => place === event.target.value) ?? "text" })}>
                  {PLACES.map((place) => (
                    <option key={place} value={place}>
                      {t(`environment.places.${place}`)}
                    </option>
                  ))}
                </select>
              </td>
              <td>
                <ValueField row={row} place={one} onChange={write} />
              </td>
              <td className="rows-tool">
                {at < form.variables.length && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("environment.removeOf", { row })}
                    title={t("rows.remove")}
                    onClick={(event) => {
                      // The focus goes to the row that takes its place: there is always one.
                      event.currentTarget.closest("tr")?.nextElementSibling?.querySelector<HTMLElement>(".rows-field-name")?.focus();
                      onChange((now) => withoutVariable(now, one.id));
                    }}
                  >
                    <Icon name="remove" />
                  </button>
                )}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** An environment: its name, its type, its variables and where its secrets may go. */
export function EnvironmentDialog({
  id: environment,
  says,
  types,
  onSave,
  onDelete,
  onCancel,
}: {
  id: string;
  /** What its file said when the dialog opened: it is saved over that, and over nothing else. */
  says: EnvironmentSaysItem;
  types: readonly EnvironmentTypeItem[];
  /** Says why it could not be saved, in words; `null` when it was. */
  onSave: (form: EnvironmentForm) => Promise<string | null>;
  onDelete: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [form, setForm] = useState(() => formOf(says));
  const change = (some: Partial<EnvironmentForm>) => setForm((now) => ({ ...now, ...some }));
  const problem = problemOf(form);
  const wrong = problem === null ? null : problem.kind === "noName" ? t("environment.noName") : t("environment.twice", { name: problem.name });
  const isOther = form.label !== NONE && !types.some((type) => type.id === form.label);
  return (
    <FormDialog
      title={t("environment.editTitle", { name: says.name ?? environment })}
      size="lg"
      confirm={t("environment.save")}
      ready={problem === null}
      start={
        <button type="button" className="button dialog-start" onClick={onDelete}>
          {t("environment.delete")}
        </button>
      }
      onConfirm={() => onSave(form)}
      onCancel={onCancel}
    >
      <div className="field-row">
        <div className="field">
          <label htmlFor={`${id}-name`}>{t("dialog.name")}</label>
          <input id={`${id}-name`} type="text" className="input" data-autofocus spellCheck={false} autoComplete="off" placeholder={environment} value={form.name} onChange={(event) => change({ name: event.target.value })} />
        </div>
        <div className="field">
          <label htmlFor={`${id}-type`}>{t("environment.type")}</label>
          <select id={`${id}-type`} className="input" value={form.label} onChange={(event) => change({ label: event.target.value })}>
            <option value={NONE}>{t("environment.noType")}</option>
            {types.map((type) => (
              <option key={type.id} value={type.id}>
                {typeName(t, type)}
              </option>
            ))}
            {/* As its file has it: another way of writing one of them, or only a label. */}
            {isOther && <option value={form.label}>{form.label}</option>}
          </select>
        </div>
      </div>
      <div className="field">
        <span className="field-label">{t("environment.variables")}</span>
        <VariablesTable form={form} onChange={setForm} />
        {wrong !== null && (
          <p className="field-error" role="alert">
            {wrong}
          </p>
        )}
        <p className="field-help">{t("environment.variablesHelp", { example: "{{name}}" })}</p>
      </div>
      <div className="field">
        <div className="check-field">
          <input id={`${id}-limited`} type="checkbox" className="checkbox" checked={form.limited} onChange={(event) => change({ limited: event.target.checked })} />
          <label htmlFor={`${id}-limited`}>{t("environment.limited")}</label>
        </div>
        {form.limited && (
          <>
            <textarea
              className="input input-code"
              rows={3}
              aria-label={t("environment.hosts")}
              aria-describedby={`${id}-hosts`}
              spellCheck={false}
              value={form.hosts}
              onChange={(event) => change({ hosts: event.target.value })}
            />
            <p id={`${id}-hosts`} className="field-help">
              {t(form.hosts.trim() === "" ? "environment.nowhere" : "environment.hostsHelp")}
            </p>
          </>
        )}
      </div>
      <div className="field">
        <label htmlFor={`${id}-description`}>{t("environment.description")}</label>
        <input id={`${id}-description`} type="text" className="input" value={form.description} onChange={(event) => change({ description: event.target.value })} />
      </div>
    </FormDialog>
  );
}
