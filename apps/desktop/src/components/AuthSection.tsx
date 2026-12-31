import { type ReactNode, useId } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { type DraftAuth, JWT_ALGORITHMS, type KeyPlace } from "../drafts";
import { errorText } from "../errorText";
import { isNoTime } from "../times";
import { useInherited } from "../useInherited";
import { Icon } from "./Icons";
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
            <PlaceField place={auth.place} onChange={onChange} />
            {help}
          </>
        );
      case "aws":
        return (
          <>
            <SecretField id={`${id}-access`} label={t("auth.accessKey")} called="aws_access_key" value={auth.accessKey} onChange={(accessKey) => onChange({ accessKey })} />
            <SecretField id={`${id}-secret`} label={t("auth.secretKey")} called="aws_secret_key" value={auth.secretKey} onChange={(secretKey) => onChange({ secretKey })} />
            <SecretField id={`${id}-session`} label={t("auth.sessionToken")} called="aws_session_token" value={auth.sessionToken} onChange={(sessionToken) => onChange({ sessionToken })} />
            <TextField id={`${id}-region`} label={t("auth.region")} called="aws_region" value={auth.region} onChange={(region) => onChange({ region })} />
            <TextField id={`${id}-service`} label={t("auth.service")} called="aws_service" value={auth.service} onChange={(service) => onChange({ service })} />
            <p className="field-help">{t("auth.awsHelp")}</p>
            {help}
          </>
        );
      case "jwt":
        return <TokenFields auth={auth} help={help} onChange={onChange} />;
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

function PlaceField({ place, onChange }: { place: KeyPlace; onChange: (change: Partial<DraftAuth>) => void }) {
  const { t } = useTranslation("shell");
  return (
    <div className="field">
      <span className="field-label" aria-hidden="true">
        {t("auth.place")}
      </span>
      <Segmented
        label={t("auth.place")}
        value={place}
        options={[
          ["header", t("auth.inHeader")],
          ["query", t("auth.inQuery")],
        ]}
        onChange={(chosen) => onChange({ place: chosen })}
      />
    </div>
  );
}

/** A token that is signed when the request is sent: what signs it, what it says and where it goes. */
function TokenFields({ auth, help, onChange }: { auth: DraftAuth; help: ReactNode; onChange: (change: Partial<DraftAuth>) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const isInHeader = auth.place === "header";
  const isWrong = isNoTime(auth.expiresIn);
  const neverEnds = auth.expiresIn.trim() === "" && !auth.claims.includes('"exp"');
  return (
    <>
      <div className="field">
        <label htmlFor={`${id}-algorithm`}>{t("auth.algorithm")}</label>
        <select id={`${id}-algorithm`} className="input" value={auth.algorithm} onChange={(event) => onChange({ algorithm: JWT_ALGORITHMS.find((one) => one === event.target.value) ?? auth.algorithm })}>
          {JWT_ALGORITHMS.map((algorithm) => (
            <option key={algorithm}>{algorithm}</option>
          ))}
        </select>
      </div>
      <SecretField id={`${id}-key`} label={t(auth.algorithm.startsWith("HS") ? "auth.sharedSecret" : "auth.privateKey")} called="jwt_key" value={auth.signingKey} onChange={(signingKey) => onChange({ signingKey })} />
      {help}
      <JsonField id={`${id}-claims`} label={t("auth.claims")} rows={4} example='{ "iss": "shop", "sub": "{{user}}" }' value={auth.claims} onChange={(claims) => onChange({ claims })} />
      <div className="field settings-number">
        <label htmlFor={`${id}-expires`}>{t("auth.expiresIn")}</label>
        <input
          id={`${id}-expires`}
          className="input input-number"
          inputMode="numeric"
          autoComplete="off"
          value={auth.expiresIn}
          aria-invalid={isWrong}
          aria-describedby={`${id}-expires-says`}
          onChange={(event) => onChange({ expiresIn: event.target.value })}
        />
        {isWrong ? (
          <p id={`${id}-expires-says`} className="field-error" role="alert">
            <Icon name="error" />
            <span>{t("options.noTime")}</span>
          </p>
        ) : (
          <p id={`${id}-expires-says`} className="field-help">
            {t(neverEnds ? "auth.neverEnds" : "auth.expiresHelp")}
          </p>
        )}
      </div>
      <JsonField id={`${id}-header`} label={t("auth.tokenHeader")} rows={2} example='{ "kid": "2026" }' value={auth.tokenHeader} onChange={(tokenHeader) => onChange({ tokenHeader })} />
      <PlaceField place={auth.place} onChange={onChange} />
      <TextField
        id={`${id}-name`}
        label={t(isInHeader ? "auth.headerName" : "auth.parameterName")}
        called=""
        takesVariables={false}
        example={isInHeader ? "Authorization" : "access_token"}
        value={auth.tokenName}
        onChange={(tokenName) => onChange({ tokenName })}
      />
      <TextField id={`${id}-prefix`} label={t("auth.prefix")} called="" value={auth.prefix ?? (isInHeader ? "Bearer" : "")} onChange={(prefix) => onChange({ prefix })} />
    </>
  );
}

/** A JSON object of a few lines, with variables. */
function JsonField({ id, label, rows, example, value, onChange }: { id: string; label: string; rows: number; example: string; value: string; onChange: (value: string) => void }) {
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <textarea id={id} className="input input-code" rows={rows} placeholder={example} spellCheck={false} value={value} onChange={(event) => onChange(event.target.value)} />
    </div>
  );
}

/** How the folders of the request say who sends it, and which one does. */
function Inherited({ folder }: { folder: string }) {
  const { t } = useTranslation("shell");
  const said = useInherited(commands.inheritedAuth, folder);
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

type TextFieldProps = FieldProps & { readonly isSecret?: boolean; readonly takesVariables?: boolean; readonly example?: string };

function TextField({ id, label, called, value, isSecret = false, takesVariables = true, example, onChange }: TextFieldProps) {
  // What is a secret is not seen, and which variable has it is.
  const type = isSecret && value !== "" && !value.includes("{{") ? "password" : "text";
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <VariableField id={id} type={type} className="input input-code" called={called} isSecret={isSecret} takesVariables={takesVariables} placeholder={example} value={value} onChange={onChange} />
    </div>
  );
}

function SecretField(props: FieldProps) {
  return <TextField {...props} isSecret />;
}
