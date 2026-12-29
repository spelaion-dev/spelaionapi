import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Written } from "../drafts";
import type { RowsKind } from "../rowsText";
import { isSaidBy, textIn, withText } from "../tables";
import { CodeEditor, type EditorPreferences } from "./CodeEditor";

/** A table of the request, written as text: one row on each line. The rows are what the text says
 *  as it is typed. When they change in another way, as when the address does, the text is written
 *  again. */
export function RowsText({
  kind,
  now,
  preferences,
  onWrite,
}: {
  kind: RowsKind;
  now: Written;
  preferences: EditorPreferences;
  onWrite: (write: (now: Written) => Partial<Written>) => void;
}) {
  const { t } = useTranslation("shell");
  const helpId = useId();
  const [text, setText] = useState(() => textIn(now, kind));
  /** What there was when the text was written. */
  const [before, setBefore] = useState(now);
  /** How many times it was written again: the editor starts again with each. */
  const [writing, setWriting] = useState(0);
  if (!isSaidBy(now, kind, text)) {
    setText(textIn(now, kind));
    setBefore(now);
    setWriting(writing + 1);
  }
  return (
    <>
      <div className="request-editor rows-text" role="group" aria-label={t(`rows.${kind}.caption`)} aria-describedby={helpId}>
        <CodeEditor
          key={writing}
          label={t(`rows.${kind}.asText`)}
          language="text"
          takesVariables
          initial={text}
          preferences={preferences}
          onChange={(text) => {
            setText(text);
            onWrite((now) => withText(now, kind, text, before));
          }}
        />
      </div>
      <p id={helpId} className="rows-help field-help">
        {t("rows.textHelp")} {kind === "part" && t("rows.part.textHelp")}
      </p>
    </>
  );
}
