import type { TFunction } from "i18next";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TypedSecretItem } from "../bindings";
import { typeName } from "../environmentTexts";
import type { SendAsk } from "../sends";
import { ConfirmDialog } from "./ConfirmDialog";
import { FormDialog } from "./RequestDialogs";

/** What the person answers to a send that asks. */
export type SendAnswer = { readonly kind: "secrets"; readonly typed: TypedSecretItem[] } | { readonly kind: "yes" } | { readonly kind: "no" };

/** What is asked, and that anybody could be who it goes to. */
const withUnverified = (t: TFunction<"shell">, text: string, unverified: boolean) => (unverified ? `${text} ${t("unverified.why")}` : text);

type Typed = Readonly<Record<string, { readonly secret: string; readonly keep: boolean }>>;
const NOTHING_TYPED = { secret: "", keep: false };

function SecretsDialog({ ask, onAnswer }: { ask: Extract<SendAsk, { kind: "secrets" }>; onAnswer: (answer: SendAnswer) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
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
        <div key={name} className="field">
          <label htmlFor={`${id}-${at}`}>{name}</label>
          <input
            id={`${id}-${at}`}
            type="password"
            className="input"
            data-autofocus={at === 0 || undefined}
            autoComplete="off"
            spellCheck={false}
            value={of(name).secret}
            onChange={(event) => write(name, { secret: event.target.value })}
          />
          {canBeKept && (
            <div className="check-field">
              <input id={`${id}-${at}-keep`} type="checkbox" className="checkbox" checked={of(name).keep} onChange={(event) => write(name, { keep: event.target.checked })} />
              <label htmlFor={`${id}-${at}-keep`}>{t("ask.keep")}</label>
            </div>
          )}
        </div>
      ))}
    </FormDialog>
  );
}

/** What the core asks before it sends the request of a tab. Saying no sends nothing. */
export function SendAskDialog({ ask, onAnswer }: { ask: SendAsk; onAnswer: (answer: SendAnswer) => void }) {
  const { t } = useTranslation("shell");
  switch (ask.kind) {
    case "secrets":
      return <SecretsDialog ask={ask} onAnswer={onAnswer} />;
    case "confirm": {
      const { method, to, why, environment, unverified } = ask;
      const type = environment.type === null ? environment.label : typeName(t, environment.type);
      return (
        <ConfirmDialog
          title={t("ask.confirmTitle", { name: type === null ? environment.name : t("environment.withType", { name: environment.name, type }) })}
          text={withUnverified(t, t(`ask.why.${why}`, { method, to }), unverified)}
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
