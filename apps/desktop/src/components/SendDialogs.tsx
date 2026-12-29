import type { TFunction } from "i18next";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { RouteAnswerItem, TypedSecretItem } from "../bindings";
import { typeName } from "../environmentTexts";
import type { Ask, RouteAsk, SendAsk } from "../sends";
import { ConfirmDialog } from "./ConfirmDialog";
import { FormDialog } from "./RequestDialogs";

/** What the person answers to a send that asks. */
export type SendAnswer = { readonly kind: "secrets"; readonly typed: TypedSecretItem[] } | { readonly kind: "route"; /** Of the question. */ readonly number: number; readonly answer: RouteAnswerItem } | { readonly kind: "yes" } | { readonly kind: "no" };

/** What is asked, and that anybody could be who it goes to. */
const withUnverified = (t: TFunction<"shell">, text: string, unverified: boolean) => (unverified ? `${text} ${t("unverified.why")}` : text);

type TypedOne = { readonly secret: string; readonly keep: boolean };
type Typed = Readonly<Record<string, TypedOne>>;
const NOTHING_TYPED: TypedOne = { secret: "", keep: false };

function SecretField({ label, focus, canBeKept, seen = false, typed, onChange }: { label: string; focus: boolean; canBeKept: boolean; /** It is no secret: it can be read as it is typed. */ seen?: boolean; typed: TypedOne; onChange: (change: Partial<TypedOne>) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input id={id} type={seen ? "text" : "password"} className="input" data-autofocus={focus || undefined} autoComplete="off" spellCheck={false} value={typed.secret} onChange={(event) => onChange({ secret: event.target.value })} />
      {canBeKept && (
        <div className="check-field">
          <input id={`${id}-keep`} type="checkbox" className="checkbox" checked={typed.keep} onChange={(event) => onChange({ keep: event.target.checked })} />
          <label htmlFor={`${id}-keep`}>{t("ask.keep")}</label>
        </div>
      )}
    </div>
  );
}

function SecretsDialog({ ask, onAnswer }: { ask: Extract<SendAsk, { kind: "secrets" }>; onAnswer: (answer: SendAnswer) => void }) {
  const { t } = useTranslation("shell");
  const [typed, setTyped] = useState<Typed>({});
  const of = (name: string) => (Object.hasOwn(typed, name) ? typed[name] : undefined) ?? NOTHING_TYPED;
  const write = (name: string, change: Partial<Typed[string]>) => setTyped((now) => ({ ...now, [name]: { ...NOTHING_TYPED, ...(Object.hasOwn(now, name) ? now[name] : {}), ...change } }));
  return (
    <FormDialog
      title={t("ask.secretsTitle")}
      description={withUnverified(t, t("ask.secretsText", { name: ask.environment?.name ?? "" }), ask.environment?.unverified ?? false)}
      confirm={t("request.send")}
      ready={ask.asked.every(({ name }) => of(name).secret !== "")}
      onConfirm={async () => {
        onAnswer({ kind: "secrets", typed: ask.asked.map(({ name }) => ({ name, ...of(name) })) });
        return null;
      }}
      onCancel={() => onAnswer({ kind: "no" })}
    >
      {ask.asked.map(({ name, canBeKept }, at) => (
        <SecretField key={name} label={name} focus={at === 0} canBeKept={canBeKept} typed={of(name)} onChange={(change) => write(name, change)} />
      ))}
    </FormDialog>
  );
}

type TextQuestion = Exclude<RouteAsk["question"], { kind: "unknownHost" }>;

/** How a question of the way is worded: its own server says the last one. */
function wordsOf(t: TFunction<"shell">, question: TextQuestion): { readonly title: string; readonly text: string; readonly label: string } {
  switch (question.kind) {
    case "passphrase": {
      const { hop, file, again } = question;
      const text = t("ask.passphraseText", { hop, file });
      return { title: t("ask.passphraseTitle"), text: again ? `${t("ask.again")} ${text}` : text, label: t("ask.passphrase") };
    }
    case "password": {
      const { hop, user, host } = question;
      return { title: t("ask.passwordTitle"), text: t("ask.passwordText", { hop, user, host }), label: t("ask.password") };
    }
    case "proxyPassword": {
      const { user, host } = question;
      return { title: t("ask.passwordTitle"), text: t("ask.proxyText", { user, host }), label: t("ask.password") };
    }
    case "challenge": {
      const { hop, host, instructions, prompt } = question;
      const text = t("ask.challengeText", { hop, host });
      return { title: t("ask.challengeTitle"), text: instructions.trim() === "" ? text : `${text} ${t("ask.itSays", { said: instructions.trim() })}`, label: prompt.trim() === "" ? t("ask.answer") : prompt.trim() };
    }
    default: {
      const unknown: never = question;
      return unknown;
    }
  }
}

function RouteTextDialog({ question, onAnswer }: { question: TextQuestion; onAnswer: (answer: RouteAnswerItem) => void }) {
  const { t } = useTranslation("shell");
  const [typed, setTyped] = useState(NOTHING_TYPED);
  const { title, text, label } = wordsOf(t, question);
  const isChallenge = question.kind === "challenge";
  return (
    <FormDialog
      title={title}
      description={text}
      confirm={t("ask.goOn")}
      ready={isChallenge || typed.secret !== ""}
      onConfirm={async () => {
        onAnswer({ kind: "text", ...typed });
        return null;
      }}
      onCancel={() => onAnswer({ kind: "no" })}
    >
      <SecretField label={label} focus canBeKept={!isChallenge && question.canBeKept} seen={isChallenge && question.echo} typed={typed} onChange={(change) => setTyped((now) => ({ ...now, ...change }))} />
    </FormDialog>
  );
}

/** What is asked while the way to the server is opened. Nothing has been sent to it. */
function RouteDialog({ question, onAnswer }: { question: RouteAsk["question"]; onAnswer: (answer: RouteAnswerItem) => void }) {
  const { t } = useTranslation("shell");
  if (question.kind !== "unknownHost") return <RouteTextDialog question={question} onAnswer={onAnswer} />;
  const { hop, host, port, algorithm, fingerprint } = question;
  return (
    <ConfirmDialog
      title={t("ask.hostTitle", { host })}
      text={t("ask.hostText", { hop, host, port })}
      exact={`${algorithm} ${fingerprint}`}
      confirm={t("ask.hostConfirm")}
      unhurried
      cancel={t("ask.dismiss")}
      onConfirm={() => onAnswer({ kind: "yes" })}
      onCancel={() => onAnswer({ kind: "no" })}
    />
  );
}

/** What the core asks to send the request of a tab. Saying no sends nothing. */
export function SendAskDialog({ ask, onAnswer }: { ask: Ask; onAnswer: (answer: SendAnswer) => void }) {
  const { t } = useTranslation("shell");
  switch (ask.kind) {
    case "secrets":
      return <SecretsDialog ask={ask} onAnswer={onAnswer} />;
    case "asking":
      return <RouteDialog question={ask.question} onAnswer={(answer) => onAnswer({ kind: "route", number: ask.number, answer })} />;
    case "confirm": {
      const { method, to, tokenFrom, loginAt, why, environment, unverified } = ask;
      const type = environment.type === null ? environment.label : typeName(t, environment.type);
      const asked = t(`ask.why.${why}`, { method, to });
      const token = tokenFrom === null ? null : loginAt === null ? t("ask.token", { to: tokenFrom }) : t("ask.tokenInBrowser", { to: tokenFrom, page: loginAt });
      return (
        <ConfirmDialog
          title={t("ask.confirmTitle", { name: type === null ? environment.name : t("environment.withType", { name: environment.name, type }) })}
          text={withUnverified(t, token === null ? asked : `${asked} ${token}`, unverified)}
          confirm={t("ask.confirm", { method })}
          cancel={t("ask.dismiss")}
          onConfirm={() => onAnswer({ kind: "yes" })}
          onCancel={() => onAnswer({ kind: "no" })}
        />
      );
    }
    default: {
      const unknown: never = ask;
      return unknown;
    }
  }
}
