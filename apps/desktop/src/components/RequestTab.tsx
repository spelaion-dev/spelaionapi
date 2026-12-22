import { memo } from "react";
import { useTranslation } from "react-i18next";
import type { Draft } from "../drafts";
import { CodeEditor, type EditorPreferences } from "./CodeEditor";

/** An open request: for now its body, written as JSON. It stays in the page while another tab is
 *  in front, so its editor keeps its cursor and its undo. */
export const RequestTab = memo(function RequestTab({
  draft,
  active,
  preferences,
  onBody,
}: {
  draft: Draft;
  active: boolean;
  preferences: EditorPreferences;
  onBody: (id: number, body: string) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <section id={`tab-panel-${draft.id}`} className="tab-panel" role="tabpanel" aria-labelledby={`tab-${draft.id}`} hidden={!active}>
      <h2 className="request-heading">{t("request.body")}</h2>
      <CodeEditor label={t("request.bodyEditor")} initial={draft.body} preferences={preferences} onChange={(body) => onBody(draft.id, body)} />
    </section>
  );
});
