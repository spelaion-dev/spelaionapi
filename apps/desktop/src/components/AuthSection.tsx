import { type ReactNode, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError_Serialize as CommandError, commands, type InheritedAuthItem } from "../bindings";
import type { DraftAuth } from "../drafts";
import { errorText } from "../errorText";
import { Segmented } from "./Segmented";
import { VariableField } from "./VariableField";

/** Who sends a request, for the kind that is chosen. What each folder gives is said by the core. */
export function AuthSection({ auth, folder, onChange }: { auth: DraftAuth; folder: string | null; onChange: (change: Partial<DraftAuth>) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const help = <p className="field-help">{t("auth.secretHelp", { example: "{{token}}" })}</p>;
  const fields = (): ReactNode => {
    switch (auth.kind) {
      case "inherit":
        return folder === null ? <p className="field-help">{t("auth.noFolder")}</p> : <Inherited folder={folder} />;
      case "none":
        return <p className="field-help">{t("auth.noneHelp")}</p>;
      case "basic":
        return (
          <>
            <TextField id={`${id}-user`} label={t("auth.username")} called="user" value={auth.username} onChange={(username) => onChange({ username })} />
            <SecretField id={`${id}-password`} label={t("auth.password")} called="password" value={auth.password} onChange={(password) => onChange({ password })} />
            {help}
          </>
        );
      case "bearer":
        return (
          <>
            <SecretField id={`${id}-token`} label={t("auth.token")} called="token" value={auth.token} onChange={(token) => onChange({ token })} />
            {help}
          </>
        );
      case "apiKey":
        return (
          <>
            <TextField id={`${id}-name`} label={t("auth.keyName")} called="" takesVariables={false} value={auth.keyName} onChange={(keyName) => onChange({ keyName })} />
            <SecretField id={`${id}-value`} label={t("auth.keyValue")} called="api_key" value={auth.keyValue} onChange={(keyValue) => onChange({ keyValue })} />
            <div className="field">
              <span className="field-label" aria-hidden="true">
                {t("auth.place")}
              </span>
              <Segmented
                label={t("auth.place")}
                value={auth.place}
                options={[
                  ["header", t("auth.inHeader")],
                  ["query", t("auth.inQuery")],
                ]}
                onChange={(place) => onChange({ place })}
              />
            </div>
            {help}
          </>
        );
      case "oauth2": {
        const byBrowser = auth.grant === "authorizationCode";
        return (
          <>
            <div className="field">
              <span className="field-label" aria-hidden="true">
                {t("auth.grant")}
              </span>
              <Segmented
                label={t("auth.grant")}
                value={auth.grant}
                options={[
                  ["clientCredentials", t("auth.grants.clientCredentials")],
                  ["authorizationCode", t("auth.grants.authorizationCode")],
                ]}
                describedBy={`${id}-grant-help`}
                onChange={(grant) => onChange({ grant })}
              />
              <p id={`${id}-grant-help`} className="field-help">
                {t(`auth.tokenHelp.${auth.grant}`)}
              </p>
            </div>
            {byBrowser && <TextField id={`${id}-authorization-url`} label={t("auth.authorizationUrl")} called="authorization_url" value={auth.authorizationUrl} onChange={(authorizationUrl) => onChange({ authorizationUrl })} />}
            <TextField id={`${id}-token-url`} label={t("auth.tokenUrl")} called="token_url" value={auth.tokenUrl} onChange={(tokenUrl) => onChange({ tokenUrl })} />
            <TextField id={`${id}-client-id`} label={t("auth.clientId")} called="client_id" value={auth.clientId} onChange={(clientId) => onChange({ clientId })} />
            <SecretField id={`${id}-client-secret`} label={t("auth.clientSecret")} called="client_secret" value={auth.clientSecret} onChange={(clientSecret) => onChange({ clientSecret })} />
            <p className="field-help">{t("auth.secretHelp", { example: "{{client_secret}}" })}</p>
            <TextField id={`${id}-scope`} label={t("auth.scope")} called="scope" value={auth.scope} onChange={(scope) => onChange({ scope })} />
            {byBrowser && (
              <>
                <TextField id={`${id}-redirect-url`} label={t("auth.redirectUrl")} called="" takesVariables={false} value={auth.redirectUrl} onChange={(redirectUrl) => onChange({ redirectUrl })} />
                <p className="field-help">{t("auth.redirectHelp")}</p>
              </>
            )}
          </>
        );
      }
      default: {
        const unknown: never = auth.kind;
        return unknown;
      }
    }
  };
  return (
    <div className="request-section">
      <div className="form request-auth">{fields()}</div>
    </div>
  );
}

type Said = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly said: InheritedAuthItem | null };

/** How the folders of the request say who sends it, and which one does. */
function Inherited({ folder }: { folder: string }) {
  const { t } = useTranslation("shell");
  const [said, setSaid] = useState<Said>({ kind: "asking" });
  useEffect(() => {
    let isLast = true;
    void commands.inheritedAuth(folder).then((result) => {
      if (isLast) setSaid(result.status === "ok" ? { kind: "known", said: result.data } : { kind: "failed", error: result.error });
    });
    return () => {
      isLast = false;
    };
  }, [folder]);
  switch (said.kind) {
    case "asking":
      return null;
    case "failed":
      return (
        <p className="field-error" role="alert">
          {errorText(t, said.error)}
        </p>
      );
    case "known":
      if (said.said === null) return <p className="field-help">{t("auth.nothingInherited")}</p>;
      return <p className="field-help">{t("auth.inherited", { kind: t(`auth.kinds.${said.said.auth.type}`), file: said.said.file })}</p>;
    default: {
      const unknown: never = said;
      return unknown;
    }
  }
}

/** `called`: the name that a variable made of it is offered. */
type FieldProps = { readonly id: string; readonly label: string; readonly called: string; readonly value: string; readonly onChange: (value: string) => void };

function TextField({ id, label, called, value, isSecret = false, takesVariables = true, onChange }: FieldProps & { readonly isSecret?: boolean; readonly takesVariables?: boolean }) {
  // What is a secret is not seen, and which variable has it is.
  const type = isSecret && value !== "" && !value.includes("{{") ? "password" : "text";
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <VariableField id={id} type={type} className="input input-code" called={called} isSecret={isSecret} takesVariables={takesVariables} value={value} onChange={onChange} />
    </div>
  );
}

function SecretField(props: FieldProps) {
  return <TextField {...props} isSecret />;
}
