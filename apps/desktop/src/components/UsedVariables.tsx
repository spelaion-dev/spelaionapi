import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, type DraftItem, type UsedVariableItem_Serialize as UsedVariableItem } from "../bindings";
import { worthText } from "../environmentTexts";
import { errorText } from "../errorText";
import type { Environments } from "../useEnvironments";
import { hasValue, type Worth } from "../useVariables";
import { Icon } from "./Icons";

/** How long the person stops writing before the core is asked again, in milliseconds. */
const WAIT = 200;

type Used = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly variables: readonly UsedVariableItem[] };

/** What a variable is worth, or what is said of that: only a value looks like one. */
export function WorthText({ worth }: { worth: Worth }) {
  const { t } = useTranslation("shell");
  const text = worthText(t, worth);
  if ((worth.kind === "text" || worth.kind === "captured") && worth.text) return text;
  return <span className={hasValue(worth) ? "variable-note" : "variable-problem"}>{text}</span>;
}

/** The variables that the request uses and what each one is worth where it would be sent. The
 *  core says them, and gives no secret. `captured` counts the times that what was captured has
 *  changed, and `onCaptured` that it does here. */
export function UsedVariables({ draft, environments, captured, onCaptured }: { draft: DraftItem; environments: Environments; captured: number; onCaptured: () => void }) {
  const { t } = useTranslation("shell");
  const [used, setUsed] = useState<Used>({ kind: "asking" });
  const forget = async (id: number) => {
    const result = await commands.forgetCaptured(draft.environment ?? null, id);
    if (result.status === "error") setUsed({ kind: "failed", error: result.error });
    else onCaptured();
  };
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
  }, [asked, environments, captured]);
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
        <div className="request-section" tabIndex={-1}>
          <table className="rows">
            <caption className="visually-hidden">{t("variables.caption")}</caption>
            <thead>
              <tr>
                <th scope="col" className="rows-name">
                  {t("rows.name")}
                </th>
                <th scope="col">{t("rows.value")}</th>
                <th scope="col" className="rows-tool">
                  <span className="visually-hidden">{t("variables.forget")}</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {used.variables.map(({ name, worth }) => (
                <tr key={name}>
                  <th scope="row" className="rows-fixed">
                    {name}
                  </th>
                  <td className="rows-fixed">
                    <WorthText worth={worth} />
                    {worth.kind === "captured" && worth.text !== null && <p className="field-help">{t("variables.captured")}</p>}
                  </td>
                  <td className="rows-tool">
                    {(worth.kind === "captured" || worth.kind === "notCaptured") && (
                      <button
                        type="button"
                        className="icon-button"
                        aria-label={t("variables.forgetOf", { name })}
                        title={t("variables.forget")}
                        onClick={(event) => {
                          // The button goes away with what it forgets.
                          event.currentTarget.closest<HTMLElement>(".request-section")?.focus();
                          void forget(worth.id);
                        }}
                      >
                        <Icon name="remove" />
                      </button>
                    )}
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
