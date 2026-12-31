import { useTranslation } from "react-i18next";
import type { ExampleItem_Serialize as ExampleItem } from "../bindings";
import { errorText, fileProblemText } from "../errorText";
import { toneOf } from "../sends";
import type { Examples } from "../useExamples";
import { Icon } from "./Icons";

/** The answers that are kept beside a saved request. Showing one sends nothing. */
export function ExamplesSection({ examples, onShow, onDelete }: { examples: Examples; onShow: (own: string) => void; onDelete: (example: ExampleItem) => void }) {
  const { t } = useTranslation("shell");
  if (examples.kind === "unknown") return null;
  if (examples.kind === "failed") {
    return (
      <p className="field-error request-refused" role="alert">
        {errorText(t, examples.error)}
      </p>
    );
  }
  const { found } = examples;
  return (
    <>
      {found.problems.map((problem) => (
        <p key={problem.file} className="request-warning">
          {fileProblemText(t, problem)}
        </p>
      ))}
      {found.examples.length === 0 && found.problems.length === 0 && <p className="answer-empty">{t("examples.none")}</p>}
      {found.examples.length > 0 && (
        <table className="rows examples">
          <caption className="visually-hidden">{t("examples.section")}</caption>
          <thead>
            <tr>
              <th scope="col">{t("rows.name")}</th>
              <th scope="col" className="rows-kind">
                {t("examples.status")}
              </th>
              <th scope="col" className="rows-kind">
                <span className="visually-hidden">{t("examples.show")}</span>
              </th>
              <th scope="col" className="rows-tool">
                <span className="visually-hidden">{t("examples.delete")}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {found.examples.map((example) => (
              <tr key={example.own}>
                <th scope="row" className="rows-fixed">
                  {example.name}
                  {example.problem !== null && <p className="field-error">{fileProblemText(t, example.problem)}</p>}
                </th>
                <td className="rows-fixed">
                  {example.status !== null && (
                    <span className="example-status" data-tone={toneOf(example.status)}>
                      {example.status}
                    </span>
                  )}
                </td>
                <td className="rows-fixed">
                  {example.problem === null && (
                    <button type="button" className="button" aria-label={t("examples.showOf", { name: example.name })} onClick={() => onShow(example.own)}>
                      {t("examples.show")}
                    </button>
                  )}
                </td>
                <td className="rows-tool">
                  <button type="button" className="icon-button" aria-label={t("examples.deleteOf", { name: example.name })} title={t("examples.delete")} onClick={() => onDelete(example)}>
                    <Icon name="remove" />
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </>
  );
}
