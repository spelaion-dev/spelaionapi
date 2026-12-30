import { type ReactNode, type Ref, useId } from "react";
import { useTranslation } from "react-i18next";
import type { DraftBody } from "../drafts";
import { CodeEditor, type EditorHandle, type EditorPreferences } from "./CodeEditor";

/** What a GraphQL server is asked: its document, written here or in a file, the variables that go
 *  with it and which of its operations runs. `ref` is of the editor of its variables. */
export function GraphQlBody({
  id,
  hidden,
  body,
  file,
  preferences,
  onWrite,
  ref,
}: {
  /** The tab's. */
  id: number;
  hidden: boolean;
  body: DraftBody;
  /** Where its file is chosen. */
  file: ReactNode;
  preferences: EditorPreferences;
  onWrite: (change: Partial<DraftBody>) => void;
  ref: Ref<EditorHandle>;
}) {
  const { t } = useTranslation("shell");
  const operation = `graphql-operation-${id}${useId()}`;
  return (
    <div className="request-graphql" hidden={hidden}>
      {/* It stays when a file is chosen: what is written in it, and its undo, are not lost. */}
      <div className="request-editor" hidden={body.fromFile}>
        <CodeEditor label={t("request.graphql.query")} language="graphql" takesVariables={body.variables} initial={body.query} preferences={preferences} onChange={(query) => onWrite({ query })} />
      </div>
      {body.fromFile && file}
      <div className="request-graphql-bar">
        <span>{t("request.graphql.variables")}</span>
        <label htmlFor={operation}>
          {t("request.graphql.operation")}
          <input id={operation} className="input" autoComplete="off" spellCheck={false} placeholder={t("request.graphql.operationHelp")} value={body.operation} onChange={(event) => onWrite({ operation: event.target.value })} />
        </label>
      </div>
      <div className="request-editor">
        <CodeEditor ref={ref} label={t("request.graphql.variables")} language="json" takesVariables={body.variables} initial={body.queryVariables} preferences={preferences} onChange={(queryVariables) => onWrite({ queryVariables })} />
      </div>
    </div>
  );
}
