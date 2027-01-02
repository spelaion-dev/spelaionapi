import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError } from "../bindings";
import { errorText } from "../errorText";
import { CodeEditor, type EditorPreferences } from "./CodeEditor";
import { Dialog } from "./Dialog";
import { Documentation } from "./Documentation";
import { Segmented } from "./Segmented";

/** The documentation of a folder, read as a page or written. It is saved only over what was read. */
export function DocumentationDialog({ folder, name, preferences, onClose }: { folder: string; name: string; preferences: EditorPreferences; onClose: () => void }) {
  const { t } = useTranslation("shell");
  /** What its file said; `null` until it is read. */
  const [was, setWas] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [isWritten, setWritten] = useState(false);
  const [isSaving, setSaving] = useState(false);
  const [isLeaving, setLeaving] = useState(false);
  const [problem, setProblem] = useState<CommandError | null>(null);
  useEffect(() => {
    let isLast = true;
    void commands.readFolderDocumentation(folder).then((result) => {
      if (!isLast) return;
      if (result.status === "ok") {
        setWas(result.data);
        setText(result.data);
      } else setProblem(result.error);
    });
    return () => {
      isLast = false;
    };
  }, [folder]);
  const isChanged = was !== null && text !== was;
  const save = async () => {
    if (was === null || isSaving) return;
    setSaving(true);
    const result = await commands.saveFolderDocumentation(folder, was, text);
    setSaving(false);
    if (result.status === "ok") onClose();
    else setProblem(result.error);
  };
  return (
    <Dialog title={t("documentation.title", { name })} size="lg" onCancel={() => (isChanged && !isLeaving ? setLeaving(true) : isLeaving ? setLeaving(false) : onClose())}>
      <div className="documentation-dialog">
        {was !== null && (
          <>
            <Segmented
              label={t("documentation.how")}
              value={isWritten ? "write" : "read"}
              options={[
                ["read", t("documentation.read")],
                ["write", t("documentation.write")],
              ]}
              onChange={(how) => setWritten(how === "write")}
            />
            <div className="documentation-frame">
              {isWritten ? (
                <div className="request-editor">
                  <CodeEditor label={t("documentation.editor")} language="text" takesVariables={false} initial={text} preferences={preferences} onChange={setText} />
                </div>
              ) : (
                <Documentation text={text} folder={folder} empty={t("documentation.emptyFolder")} onWrite={() => setWritten(true)} />
              )}
            </div>
          </>
        )}
        {problem !== null && (
          <p className="dialog-error" role="alert">
            {errorText(t, problem)}
          </p>
        )}
        {isLeaving && (
          <p className="dialog-text" role="alert">
            {t("discard.text", { name: t("request.documentation") })}
          </p>
        )}
      </div>
      <div className="dialog-actions">
        {isLeaving ? (
          <>
            <button key="keep" type="button" className="button" autoFocus onClick={() => setLeaving(false)}>
              {t("documentation.keep")}
            </button>
            <button key="lose" type="button" className="button button-danger" onClick={onClose}>
              {t("discard.confirm")}
            </button>
          </>
        ) : (
          <>
            <button key="close" type="button" className="button" onClick={() => (isChanged ? setLeaving(true) : onClose())}>
              {t("dialog.close")}
            </button>
            <button key="save" type="button" className="button button-primary" disabled={!isChanged || isSaving} onClick={() => void save()}>
              {t("discard.save")}
            </button>
          </>
        )}
      </div>
    </Dialog>
  );
}
