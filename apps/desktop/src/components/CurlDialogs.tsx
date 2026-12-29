import { useEffect, useId, useState } from "react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { CommandError_Serialize as CommandError, CodeItem, CodeLanguageItem, CopiedItem, NotInCodeItem, ShellItem } from "../bindings";
import type { PastedReport } from "../drafts";
import { errorText } from "../errorText";
import { platformOf } from "../platform";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { FormDialog } from "./RequestDialogs";
import { Segmented } from "./Segmented";

const SHELLS = ["bash", "powerShell", "cmd"] as const satisfies readonly ShellItem[];
const LANGUAGES = ["python", "javaScript", "go", "java", "cSharp", "php", "ruby", "kotlin", "powerShell", "swift", "c", "rust", "dart", "r", "wget", "httpie", "http", "agent"] as const satisfies readonly CodeLanguageItem[];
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

type Written<T> = { readonly status: "ok"; readonly data: T } | { readonly status: "error"; readonly error: CommandError };

const ownShell = (): ShellItem => (platformOf(navigator.userAgent) === "windows" ? "powerShell" : "bash");

/** What is copied of a request, to be read before it is. What may be secret is hidden until it is
 *  asked for, each time that the dialog opens. */
function CopyDialog<T extends CopiedItem>({
  title,
  description,
  label,
  rows,
  written,
  choices,
  onWrite,
  leftOut,
  onCancel,
}: {
  title: string;
  description: string;
  /** The name of the text. */
  label: string;
  rows: number;
  /** Who it is written for: with another one, it is written again. */
  written: string;
  /** Where the person says who it is written for. */
  choices: ReactNode;
  onWrite: (secrets: boolean) => Promise<Written<T>>;
  /** What the text does not have, in words. */
  leftOut?: (copied: T) => readonly string[];
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const [textId, secretsId] = [useId(), useId()];
  const [secrets, setSecrets] = useState(false);
  const [copied, setCopied] = useState<T | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  // The tab does not change behind the dialog: it is written again only for these two.
  useEffect(() => {
    let isLast = true;
    setDone(false);
    void onWrite(secrets).then((result) => {
      if (!isLast) return;
      setCopied(result.status === "ok" ? result.data : null);
      setProblem(result.status === "ok" ? null : errorText(t, result.error));
    });
    return () => {
      isLast = false;
    };
    // `onWrite` is another one each time that the app is drawn.
  }, [written, secrets, t]);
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
  const missing = copied === null ? [] : (leftOut?.(copied) ?? []);
  return (
    <Dialog title={title} description={description} size="md" onCancel={onCancel}>
      <div className="form">
        {choices}
        <div className="field">
          <label htmlFor={textId}>{label}</label>
          <textarea id={textId} className="input input-code" rows={rows} readOnly spellCheck={false} value={copied?.text ?? ""} />
        </div>
        <div className="check-field">
          <input id={secretsId} type="checkbox" className="checkbox" checked={secrets} onChange={(event) => setSecrets(event.target.checked)} />
          <label htmlFor={secretsId}>{t("curl.withSecrets")}</label>
        </div>
        {copied !== null && (
          <p className="field-help">{secrets ? t("curl.shown") : hidden.length === 0 ? t("curl.nothingHidden") : t("curl.hidden", { names: hidden.join(", ") })}</p>
        )}
        {missing.map((one) => (
          <p key={one} className="field-help">
            {one}
          </p>
        ))}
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

function ShellField({ shell, onChange }: { shell: ShellItem; onChange: (shell: ShellItem) => void }) {
  const { t } = useTranslation("shell");
  return (
    <div className="field">
      <span className="field-label">{t("curl.writtenFor")}</span>
      <Segmented label={t("curl.writtenFor")} value={shell} options={SHELLS.map((one) => [one, t(`curl.shells.${one}`)] as const)} onChange={onChange} />
    </div>
  );
}

/** A request as a cURL command, to be copied. */
export function CopyCurlDialog({ onWrite, onCancel }: { onWrite: (shell: ShellItem, secrets: boolean) => Promise<Written<CopiedItem>>; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const [shell, setShell] = useState(ownShell);
  return (
    <CopyDialog
      title={t("curl.copyTitle")}
      description={t("curl.copyText")}
      label={t("curl.command")}
      rows={8}
      written={shell}
      choices={<ShellField shell={shell} onChange={setShell} />}
      onWrite={(secrets) => onWrite(shell, secrets)}
      onCancel={onCancel}
    />
  );
}

/** A request as code that sends it, to be copied. */
export function CopyCodeDialog({
  onWrite,
  onCancel,
}: {
  onWrite: (language: CodeLanguageItem, shell: ShellItem, secrets: boolean) => Promise<Written<CodeItem>>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const languageId = useId();
  const [language, setLanguage] = useState<CodeLanguageItem>("python");
  const [shell, setShell] = useState(ownShell);
  const isCommand = language === "wget" || language === "httpie";
  const missing = (one: NotInCodeItem): string => {
    switch (one.kind) {
      case "header":
        return t("code.leftOut.header", { name: one.name });
      case "body":
        return t("code.leftOut.body");
      case "file":
        return t("code.leftOut.file", { path: one.path });
      case "noType":
        return t("code.leftOut.noType");
    }
  };
  return (
    <CopyDialog
      title={t("code.title")}
      description={t("curl.copyText")}
      label={t("code.code")}
      rows={16}
      written={isCommand ? `${language} ${shell}` : language}
      choices={
        <>
          <div className="field">
            <label htmlFor={languageId}>{t("code.language")}</label>
            <select id={languageId} className="input" value={language} onChange={(event) => setLanguage(LANGUAGES.find((one) => one === event.target.value) ?? language)}>
              {LANGUAGES.map((one) => (
                <option key={one} value={one}>
                  {t(`code.languages.${one}`)}
                </option>
              ))}
            </select>
          </div>
          {isCommand && <ShellField shell={shell} onChange={setShell} />}
        </>
      }
      onWrite={(secrets) => onWrite(language, shell, secrets)}
      leftOut={(code) => code.leftOut.map(missing)}
      onCancel={onCancel}
    />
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
