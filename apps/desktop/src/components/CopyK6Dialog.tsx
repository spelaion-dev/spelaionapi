import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { CommandError_Serialize as CommandError, EnvironmentItem_Serialize as EnvironmentItem, LeftOutOfScriptItem_Serialize as LeftOut, ScriptItem_Serialize as ScriptItem } from "../bindings";
import { errorText, fileProblemText } from "../errorText";
import { Dialog } from "./Dialog";
import { TypeBadge } from "./EnvironmentPicker";
import { Icon } from "./Icons";

type Written = { readonly status: "ok"; readonly data: ScriptItem } | { readonly status: "error"; readonly error: CommandError };

/** What a field that has a whole number says; `null` when it is none of these. */
function numberIn(text: string): number | null {
  const number = /^\s*\d{1,7}\s*$/.test(text) ? Number(text) : 0;
  return number > 0 ? number : null;
}

/** The requests of a folder as a script for k6, to be copied. How much it sends and where is said
 *  before. */
export function CopyK6Dialog({
  name,
  environment,
  onWrite,
  onCancel,
}: {
  /** The folder's. */
  name: string;
  /** The one that is chosen, which says where they go. */
  environment: EnvironmentItem | null;
  onWrite: (times: number, seconds: number) => Promise<Written>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const [timesId, secondsId, textId] = [useId(), useId(), useId()];
  const [timesText, setTimes] = useState("1");
  const [secondsText, setSeconds] = useState("60");
  const [script, setScript] = useState<ScriptItem | null>(null);
  // While it is, what is shown is the one before: its numbers are others.
  const [isWriting, setWriting] = useState(true);
  const [problem, setProblem] = useState<string | null>(null);
  const [done, setDone] = useState(false);
  const [times, seconds] = [numberIn(timesText), numberIn(secondsText)];
  // Nothing of the folder changes behind the dialog: it is written again only for these two.
  useEffect(() => {
    let isLast = true;
    setDone(false);
    setWriting(true);
    if (times === null || seconds === null) {
      setScript(null);
      return;
    }
    void onWrite(times, seconds).then((result) => {
      if (!isLast) return;
      setWriting(false);
      setScript(result.status === "ok" ? result.data : null);
      setProblem(result.status === "ok" ? null : errorText(t, result.error));
    });
    return () => {
      isLast = false;
    };
    // `onWrite` is another one each time that the app is drawn.
  }, [times, seconds, t]);
  const copy = async () => {
    if (script === null) return;
    try {
      await navigator.clipboard.writeText(script.text);
      setDone(true);
    } catch (error) {
      setProblem(t("curl.notCopied", { detail: String(error) }));
    }
  };
  const why = ({ why }: LeftOut): string => {
    switch (why.kind) {
      case "doesNotLoad":
        return fileProblemText(t, why.problem);
      case "notSent":
        return errorText(t, why.error);
      case "secret":
        return t("k6.secret", { names: why.names.join(", ") });
      case "madeUp":
        return t("k6.madeUp", { name: why.name });
      case "signedForAws":
        return t("k6.signedForAws");
      case "graphQl":
        return t("k6.graphQl");
    }
  };
  const isWrong = timesText !== "" && times === null;
  const isWrongTime = secondsText !== "" && seconds === null;
  const hasText = script !== null && script.text !== "";
  return (
    <Dialog title={t("k6.title", { name })} description={t("k6.text")} size="md" onCancel={onCancel}>
      <div className="form">
        <div className="field">
          <label htmlFor={timesId}>{t("k6.times")}</label>
          <input id={timesId} className="input input-number" inputMode="numeric" autoComplete="off" data-autofocus value={timesText} aria-invalid={isWrong} aria-describedby={isWrong ? `${timesId}-error` : undefined} onChange={(event) => setTimes(event.target.value)} />
          {isWrong && (
            <p id={`${timesId}-error`} className="field-error" role="alert">
              {t("k6.notNumber")}
            </p>
          )}
        </div>
        <div className="field">
          <label htmlFor={secondsId}>{t("k6.seconds")}</label>
          <input id={secondsId} className="input input-number" inputMode="numeric" autoComplete="off" value={secondsText} aria-invalid={isWrongTime} aria-describedby={isWrongTime ? `${secondsId}-error` : undefined} onChange={(event) => setSeconds(event.target.value)} />
          {isWrongTime && (
            <p id={`${secondsId}-error`} className="field-error" role="alert">
              {t("k6.notNumber")}
            </p>
          )}
        </div>
        <div className="field k6-where">
          <span className="field-label">{t("k6.where")}</span>
          <p>
            <span>{environment === null ? t("environment.none") : environment.name}</span> {environment !== null && <TypeBadge environment={environment} />}
          </p>
          {hasText && times !== null && <p>{t("k6.sends", { total: script.requests * times, servers: script.servers.join(", ") })}</p>}
        </div>
        <div className="field">
          <label htmlFor={textId}>{t("k6.script")}</label>
          <textarea id={textId} className="input input-code" rows={10} readOnly spellCheck={false} value={script?.text ?? ""} />
        </div>
        {hasText && <p className="field-help">{script.asked.length === 0 ? t("k6.nothingAsked") : t("k6.asked", { names: script.asked.join(", ") })}</p>}
        {hasText && <p className="field-help">{t("k6.readIt")}</p>}
        {script?.notInIt.map((what) => (
          <p key={what} className="field-help">
            {t(`k6.notInIt.${what}`)}
          </p>
        ))}
        {script !== null && script.leftOut.length > 0 && (
          <div className="field-help k6-left-out">
            <p>{t("k6.leftOut")}</p>
            <ul>
              {script.leftOut.map((one, at) => (
                <li key={at}>{t("k6.leftOutOne", { name: one.name, why: why(one) })}</li>
              ))}
            </ul>
          </div>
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
          <button type="button" className="button button-primary" disabled={!hasText || isWriting} onClick={() => void copy()}>
            {t("curl.copy")}
          </button>
        </div>
      </div>
    </Dialog>
  );
}
