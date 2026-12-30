import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CookieWrittenItem } from "../bindings";
import { dateField, dateOf } from "../cookieForm";
import { errorText } from "../errorText";
import { FormDialog } from "./RequestDialogs";

/** Writes a cookie: a new one, that can be filled in from a pasted `Set-Cookie`, or one that there is. */
export function CookieDialog({
  first,
  isNew,
  areKept,
  onSave,
  onCancel,
}: {
  first: CookieWrittenItem;
  isNew: boolean;
  /** After closing the app. */
  areKept: boolean;
  /** Says why it could not, in words; `null` when it is done. */
  onSave: (cookie: CookieWrittenItem) => Promise<string | null>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [form, setForm] = useState(first);
  const [pasted, setPasted] = useState("");
  const [wrong, setWrong] = useState<string | null>(null);
  const change = (changed: Partial<CookieWrittenItem>) => setForm((now) => ({ ...now, ...changed }));
  const fill = async () => {
    const result = await commands.readSetCookie(pasted);
    if (result.status === "error") return setWrong(errorText(t, result.error));
    const { data } = result;
    setWrong(null);
    setPasted("");
    // What it does not say, the person may have written.
    setForm((now) => ({ ...data, domain: data.domain === "" ? now.domain : data.domain }));
  };
  const text = (name: "name" | "value" | "domain" | "path", label: string, focus = false) => (
    <div className="field">
      <label htmlFor={`${id}-${name}`}>{label}</label>
      <input
        id={`${id}-${name}`}
        type="text"
        className="input input-code"
        data-autofocus={focus || undefined}
        spellCheck={false}
        autoComplete="off"
        value={form[name]}
        onChange={(event) => change({ [name]: event.target.value })}
      />
    </div>
  );
  const check = (name: "andBelow" | "secure" | "httpOnly", label: string) => (
    <div className="check-field">
      <input id={`${id}-${name}`} type="checkbox" className="checkbox" checked={form[name]} onChange={(event) => change({ [name]: event.target.checked })} />
      <label htmlFor={`${id}-${name}`}>{label}</label>
    </div>
  );
  return (
    <FormDialog
      title={isNew ? t("cookies.addTitle") : t("cookies.editTitle", { name: first.name })}
      size="md"
      confirm={t("cookies.save")}
      ready={form.name.trim() !== "" && form.domain.trim() !== ""}
      onConfirm={() => onSave(form)}
      onCancel={onCancel}
    >
      {isNew && (
        <div className="field">
          <label htmlFor={`${id}-pasted`}>{t("cookies.paste")}</label>
          <textarea
            id={`${id}-pasted`}
            className="input input-code"
            rows={2}
            spellCheck={false}
            autoComplete="off"
            aria-invalid={wrong !== null}
            aria-describedby={wrong === null ? `${id}-pasted-help` : `${id}-pasted-help ${id}-wrong`}
            value={pasted}
            onChange={(event) => {
              setPasted(event.target.value);
              setWrong(null);
            }}
          />
          <p id={`${id}-pasted-help`} className="field-help">
            {t("cookies.pasteHelp")}
          </p>
          {wrong !== null && (
            <p id={`${id}-wrong`} className="field-error" role="alert">
              {wrong}
            </p>
          )}
          <div className="field-actions">
            <button type="button" className="button" disabled={pasted.trim() === ""} onClick={() => void fill()}>
              {t("cookies.fill")}
            </button>
          </div>
        </div>
      )}
      <div className="field-row field-row-even">
        {text("name", t("rows.name"), true)}
        {text("value", t("rows.value"))}
      </div>
      <div className="field-row field-row-even">
        {text("domain", t("cookies.host"))}
        {text("path", t("cookies.path"))}
      </div>
      {check("andBelow", t("cookies.andBelowField"))}
      {check("secure", t("cookies.secureField"))}
      {check("httpOnly", t("cookies.httpOnlyField"))}
      <div className="field">
        <label htmlFor={`${id}-until`}>{t("cookies.untilField")}</label>
        <input id={`${id}-until`} type="datetime-local" step={1} className="input" aria-describedby={`${id}-until-help`} value={dateField(form.expires)} onChange={(event) => change({ expires: dateOf(event.target.value) })} />
        <p id={`${id}-until-help`} className="field-help">
          {t(areKept ? "cookies.untilHelpKept" : "cookies.untilHelp")}
        </p>
      </div>
    </FormDialog>
  );
}
