import { useEffect, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { type EnvironmentColumnItem_Serialize as EnvironmentColumnItem, type CommandError_Serialize as CommandError, commands, type EnvironmentItem_Serialize as EnvironmentItem } from "../bindings";
import { firstBeside, sideBySide } from "../environmentView";
import { errorText } from "../errorText";
import { Dialog } from "./Dialog";
import { TypeBadge } from "./EnvironmentPicker";
import { WorthText } from "./UsedVariables";

/** What an environment has for a variable. Of a secret, whether it is there. */
function CellText({ cell }: { cell: EnvironmentColumnItem["cells"][string] | undefined }) {
  const { t } = useTranslation("shell");
  if (cell === undefined) return <span className="variable-problem">{t("environment.notThere")}</span>;
  switch (cell.kind) {
    case "worth":
      return <WorthText worth={cell.worth} />;
    case "kept":
      return <span className="variable-note">{t("environment.secretKept")}</span>;
    case "missing":
      return <span className="variable-problem">{t("environment.secretMissing")}</span>;
    case "asked":
      return <span className="variable-note">{t("environment.secretAsked")}</span>;
    case "elsewhere":
      return <span className="variable-note">{t("variables.secret", { reference: cell.reference })}</span>;
    case "notKnown":
      return <span className="variable-note">{t("environment.secretNotKnown", { detail: cell.detail })}</span>;
    default: {
      const unknown: never = cell;
      return unknown;
    }
  }
}

/** The environments beside each other, a column for each one, to see which one lacks a variable. */
export function EnvironmentColumns({ environments, chosen, onClose }: { environments: readonly EnvironmentItem[]; chosen: string | null; onClose: () => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [seen, setSeen] = useState(() => firstBeside(environments, chosen));
  const [columns, setColumns] = useState<readonly EnvironmentColumnItem[] | null>(null);
  const [error, setError] = useState<CommandError | null>(null);
  const [onlyLacking, setOnlyLacking] = useState(false);
  const nameOf = ({ name, team }: EnvironmentItem) => (team === null ? name : t("environment.nameInTeam", { name, team }));

  useEffect(() => {
    let isLast = true;
    const ids = environments.filter((one) => seen.has(one.id)).map((one) => one.id);
    void commands.environmentsSideBySide(ids).then((result) => {
      if (!isLast) return;
      setError(result.status === "error" ? result.error : null);
      if (result.status === "ok") setColumns(result.data);
    });
    return () => {
      isLast = false;
    };
  }, [environments, seen]);

  const all = useMemo(() => sideBySide(columns ?? []), [columns]);
  const lacking = all.filter((row) => row.lacking);
  const rows = onlyLacking ? lacking : all;
  const byId = new Map(environments.map((one) => [one.id, one]));
  const nothing = columns === null ? null : columns.length === 0 ? "noneSeen" : all.length === 0 ? "noVariables" : rows.length === 0 ? "nothingLacking" : null;
  return (
    <Dialog title={t("environment.compareTitle")} description={t("environment.compareText")} size="lg" onCancel={onClose}>
      <div className="form">
        <fieldset className="columns-choice">
          <legend className="field-label">{t("environment.compared")}</legend>
          {environments.map((one, at) => (
            <div key={one.id} className="check-field">
              <input
                id={`${id}-${at}`}
                type="checkbox"
                className="checkbox"
                checked={seen.has(one.id)}
                disabled={one.problem !== null}
                onChange={({ target: { checked } }) =>
                  setSeen((now) => {
                    const next = new Set(now);
                    if (checked) next.add(one.id);
                    else next.delete(one.id);
                    return next;
                  })
                }
              />
              <label htmlFor={`${id}-${at}`}>{one.problem === null ? nameOf(one) : t("environment.withType", { name: nameOf(one), type: t("environment.doesNotLoad") })}</label>
            </div>
          ))}
        </fieldset>
        <div className="field">
          <div className="check-field">
            <input id={`${id}-lacking`} type="checkbox" className="checkbox" checked={onlyLacking} onChange={(event) => setOnlyLacking(event.target.checked)} />
            <label htmlFor={`${id}-lacking`}>{t("environment.onlyLacking", { number: lacking.length })}</label>
          </div>
          <p className="field-help" role="status">
            {nothing !== null && t(`environment.${nothing}`)}
          </p>
        </div>
        {error !== null && (
          <p className="field-error" role="alert">
            {errorText(t, error)}
          </p>
        )}
        {columns !== null && nothing === null && (
          // It scrolls on its own, so that the names stay in sight: the arrows need the focus in it.
          <div className="columns" role="region" aria-label={t("environment.variables")} tabIndex={0}>
            <table className="rows columns-table">
              <caption className="visually-hidden">{t("environment.compareTitle")}</caption>
              <thead>
                <tr>
                  <th scope="col">{t("rows.name")}</th>
                  {columns.map((column) => {
                    const environment = byId.get(column.id);
                    return (
                      <th key={column.id} scope="col">
                        {environment === undefined ? column.id : nameOf(environment)} {environment !== undefined && <TypeBadge environment={environment} />}
                      </th>
                    );
                  })}
                </tr>
              </thead>
              <tbody>
                {rows.map(({ name, cells }) => (
                  <tr key={name}>
                    <th scope="row" className="rows-fixed">
                      {name}
                    </th>
                    {columns.map((column, at) => (
                      <td key={column.id} className="rows-fixed">
                        <CellText cell={cells[at]} />
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <div className="dialog-actions">
          <button type="button" className="button button-primary" data-autofocus onClick={onClose}>
            {t("dialog.close")}
          </button>
        </div>
      </div>
    </Dialog>
  );
}
