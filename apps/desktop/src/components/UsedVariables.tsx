import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, type DraftItem, type UsedVariableItem_Serialize as UsedVariableItem } from "../bindings";
import { errorText, fileProblemText } from "../errorText";
import type { Environments } from "../useEnvironments";

/** How long the person stops writing before the core is asked again, in milliseconds. */
const WAIT = 200;

type Used = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly variables: readonly UsedVariableItem[] };

function Worth({ worth }: { worth: UsedVariableItem["worth"] }) {
  const { t } = useTranslation("shell");
  switch (worth.kind) {
    case "text":
      return worth.text === "" ? <span className="variable-note">{t("variables.empty")}</span> : worth.text;
    case "hidden":
      return <span className="variable-note">{t("variables.hidden")}</span>;
    case "secret":
      return <span className="variable-note">{t("variables.secret", { reference: worth.reference })}</span>;
    case "none":
      return <span className="variable-problem">{t("variables.none")}</span>;
    case "missing":
      return <span className="variable-problem">{t("variables.missing", { names: worth.missing.join(", ") })}</span>;
    case "userFile":
      return <span className="variable-problem">{fileProblemText(t, worth.problem)}</span>;
    default: {
      const unknown: never = worth;
      return unknown;
    }
  }
}

/** The variables that the request uses and what each one is worth where it would be sent. The
 *  core says them, and gives no secret. */
export function UsedVariables({ draft, environments }: { draft: DraftItem; environments: Environments }) {
  const { t } = useTranslation("shell");
  const [used, setUsed] = useState<Used>({ kind: "asking" });
  const asked = JSON.stringify(draft);
  useEffect(() => {
    let isLast = true;
    const timer = setTimeout(() => {
      void commands.variablesUsed(JSON.parse(asked) as DraftItem).then((result) => {
        if (isLast) setUsed(result.status === "ok" ? { kind: "known", variables: result.data } : { kind: "failed", error: result.error });
      });
    }, WAIT);
    return () => {
      isLast = false;
      clearTimeout(timer);
    };
  }, [asked, environments]);
  switch (used.kind) {
    case "asking":
      return <div className="request-section" />;
    case "failed":
      return (
        <p className="field-error request-refused" role="alert">
          {errorText(t, used.error)}
        </p>
      );
    case "known":
      if (used.variables.length === 0) return <p className="request-section answer-empty">{t("variables.nothing", { example: "{{name}}" })}</p>;
      return (
        <div className="request-section">
          <table className="rows">
            <caption className="visually-hidden">{t("variables.caption")}</caption>
            <thead>
              <tr>
                <th scope="col" className="rows-name">
                  {t("rows.name")}
                </th>
                <th scope="col">{t("rows.value")}</th>
              </tr>
            </thead>
            <tbody>
              {used.variables.map(({ name, worth }) => (
                <tr key={name}>
                  <th scope="row" className="rows-fixed">
                    {name}
                  </th>
                  <td className="rows-fixed">
                    <Worth worth={worth} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    default: {
      const unknown: never = used;
      return unknown;
    }
  }
}
