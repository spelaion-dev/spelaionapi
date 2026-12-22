import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { CommandError_Serialize as CommandError, CopiedItem, ShellItem } from "../bindings";
import type { PastedReport } from "../drafts";
import { errorText } from "../errorText";
import { platformOf } from "../platform";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { FormDialog } from "./RequestDialogs";
import { Segmented } from "./Segmented";

const SHELLS = ["bash", "powerShell", "cmd"] as const satisfies readonly ShellItem[];
/** Its quotes say who the command was written for. */
const BY_ITSELF = "";

/** Asks for a cURL command, which a tab will show. `text` is what was pasted somewhere else and
 *  could not be read as one. */
export function PasteCurlDialog({
  text: initial,
  onPaste,
  onCancel,
}: {
  text: string;
  /** Says why it could not be read, in words; `null` when it was. */
  onPaste: (text: string, shell: ShellItem | null) => Promise<string | null>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const [textId, shellId] = [useId(), useId()];
  const [text, setText] = useState(initial);
  const [shell, setShell] = useState<ShellItem | typeof BY_ITSELF>(BY_ITSELF);
  return (
    <FormDialog
      title={t("curl.pasteTitle")}
      description={t("curl.pasteText")}
      size="md"
      confirm={t("curl.pasteConfirm")}
      ready={text.trim() !== ""}
      onConfirm={() => onPaste(text, shell === BY_ITSELF ? null : shell)}
      onCancel={onCancel}
    >
      <div className="field">
        <label htmlFor={textId}>{t("curl.command")}</label>
        <textarea id={textId} className="input input-code" rows={8} data-autofocus spellCheck={false} value={text} onChange={(event) => setText(event.target.value)} />
      </div>
      <div className="field">
        <label htmlFor={shellId}>{t("curl.writtenFor")}</label>
        <select id={shellId} className="input" value={shell} onChange={(event) => setShell(SHELLS.find((one) => one === event.target.value) ?? BY_ITSELF)}>
          <option value={BY_ITSELF}>{t("curl.byItself")}</option>
          {SHELLS.map((one) => (
            <option key={one} value={one}>
              {t(`curl.shells.${one}`)}
            </option>
          ))}
        </select>
      </div>
    </FormDialog>
  );
}

/** A request as a cURL command, to be copied. What may be secret is hidden until it is asked
 *  for, each time that the dialog opens. */
export function CopyCurlDialog({
  onWrite,
  onCancel,
}: {
  onWrite: (shell: ShellItem, secrets: boolean) => Promise<{ readonly status: "ok"; readonly data: CopiedItem } | { readonly status: "error"; readonly error: CommandError }>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const [commandId, secretsId] = [useId(), useId()];
  const [shell, setShell] = useState<ShellItem>(platformOf(navigator.userAgent) === "windows" ? "powerShell" : "bash");
  const [secrets, setSecrets] = useState(false);
  const [copied, setCopied] = useState<CopiedItem | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  // The tab does not change behind the dialog: it is written again only for these two.
  useEffect(() => {
    let isLast = true;
    setDone(false);
    void onWrite(shell, secrets).then((result) => {
      if (!isLast) return;
      setCopied(result.status === "ok" ? result.data : null);
      setProblem(result.status === "ok" ? null : errorText(t, result.error));
    });
    return () => {
      isLast = false;
    };
    // `onWrite` is another one each time that the app is drawn.
  }, [shell, secrets, t]);
  const copy = async () => {
    if (copied === null) return;
    try {
      await navigator.clipboard.writeText(copied.text);
      setDone(true);
    } catch (error) {
      setProblem(t("curl.notCopied", { detail: String(error) }));
    }
  };
  const hidden = copied?.hidden ?? [];
  return (
    <Dialog title={t("curl.copyTitle")} description={t("curl.copyText")} size="md" onCancel={onCancel}>
      <div className="form">
        <div className="field">
          <span className="field-label">{t("curl.writtenFor")}</span>
          <Segmented label={t("curl.writtenFor")} value={shell} options={SHELLS.map((one) => [one, t(`curl.shells.${one}`)] as const)} onChange={setShell} />
        </div>
        <div className="field">
          <label htmlFor={commandId}>{t("curl.command")}</label>
          <textarea id={commandId} className="input input-code" rows={8} readOnly spellCheck={false} value={copied?.text ?? ""} />
        </div>
        <div className="check-field">
          <input id={secretsId} type="checkbox" className="checkbox" checked={secrets} onChange={(event) => setSecrets(event.target.checked)} />
          <label htmlFor={secretsId}>{t("curl.withSecrets")}</label>
        </div>
        {copied !== null && (
          <p className="field-help">{secrets ? t("curl.shown") : hidden.length === 0 ? t("curl.nothingHidden") : t("curl.hidden", { names: hidden.join(", ") })}</p>
        )}
        {problem !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{problem}</span>
          </p>
        )}
        <div className="dialog-actions">
          <span className="dialog-done" role="status">
            {done && t("curl.copied")}
          </span>
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.close")}
          </button>
          <button type="button" className="button button-primary" data-autofocus disabled={copied === null} onClick={() => void copy()}>
            {t("curl.copy")}
          </button>
        </div>
      </div>
    </Dialog>
  );
}

/** What a pasted command had and its request does not, over the request. */
export function PastedNotice({ report, onClose }: { report: PastedReport; onClose: () => void }) {
  const { t } = useTranslation("shell");
  const { shell, leftOut, variables, files } = report;
  return (
    <div className="request-notice" role="status">
      <div>
        <p>{t(leftOut.length === 0 ? "curl.read" : "curl.leftOut", { shell: t(`curl.shells.${shell}`) })}</p>
        <ul>
          {leftOut.map(({ what, why }, at) => (
            <li key={at}>
              <code>{what}</code> {t(`curl.why.${why}`)}
            </li>
          ))}
          {variables.length > 0 && <li>{t("curl.variables", { names: variables.map((name) => `{{${name}}}`).join(", ") })}</li>}
          {files.length > 0 && <li>{t("curl.files", { names: files.join(", ") })}</li>}
        </ul>
      </div>
      <button type="button" className="button" onClick={onClose}>
        {t("dialog.close")}
      </button>
    </div>
  );
}
