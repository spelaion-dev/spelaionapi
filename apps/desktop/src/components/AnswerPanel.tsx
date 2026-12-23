import { type ReactNode, useId } from "react";
import { useTranslation } from "react-i18next";
import { sizeText, timeText } from "../amounts";
import type { AnswerItem, CommandError_Serialize as CommandError, HeaderItem, SendStateItem, TimingsItem } from "../bindings";
import { errorText, sendErrorText } from "../errorText";
import { BodyView } from "./BodyView";
import { UnverifiedMark } from "./EnvironmentPicker";
import { Icon } from "./Icons";
import { Segmented } from "./Segmented";

type Section = "body" | "headers" | "timings";

/** What of an answer is in sight: the tab keeps it from one answer to the next. */
export type AnswerView = {
  readonly section: Section;
  /** The body as it came, and not laid out nor drawn. */
  readonly raw: boolean;
};

export type Saving =
  | { readonly kind: "none" }
  /** The system's dialog is open, or the file is being written. */
  | { readonly kind: "asking" }
  | { readonly kind: "saved"; readonly file: string }
  | { readonly kind: "failed"; readonly error: CommandError };

/** What a status is, by its first digit. Its number is always beside its color. */
type Tone = "good" | "plain" | "warning" | "bad";

function toneOf(status: number): Tone {
  if (status >= 500) return "bad";
  if (status >= 400) return "warning";
  return status >= 200 && status < 300 ? "good" : "plain";
}

type Said = {
  readonly status: string;
  readonly tone: Tone;
  /** What changes many times a second goes apart, not said aloud. */
  readonly detail: string;
  readonly underWay: boolean;
};

/** What a request got: where the send is, and then its answer or why there is none. */
export function AnswerPanel({
  send,
  state,
  unverified,
  view,
  saving,
  fontSize,
  onView,
  onCancel,
  onSave,
}: {
  send: number;
  state: SendStateItem;
  /** Anybody could be the server: it is said for as long as the send is in sight. */
  unverified: boolean;
  view: AnswerView;
  saving: Saving;
  fontSize: number;
  onView: (change: Partial<AnswerView>) => void;
  onCancel: () => void;
  onSave: () => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const time = (milliseconds: number) => timeText(milliseconds, i18n.language);
  const size = (bytes: number) => sizeText(bytes, i18n.language);

  const said = (): Said => {
    const going = (status: string, detail = ""): Said => ({ status, tone: "plain", detail, underWay: true });
    switch (state.kind) {
      case "preparing":
        return going(t("answer.preparing"));
      case "connecting":
        return going(t(`answer.phases.${state.phase}`));
      case "waiting":
        return going(t("answer.phases.wait"));
      case "downloading":
        return going(t("answer.phases.download"), size(state.received));
      case "done": {
        const { status, reason, timings, length } = state.answer;
        return { status: `${status} ${reason}`.trim(), tone: toneOf(status), detail: `${time(timings.total)} · ${size(length)}`, underWay: false };
      }
      case "failed":
        return { status: t(`answer.failedIn.${state.error.phase}`), tone: "bad", detail: time(state.timings.total), underWay: false };
      case "cancelled":
        return { status: t("answer.cancelled"), tone: "plain", detail: "", underWay: false };
      default: {
        const unknown: never = state;
        return unknown;
      }
    }
  };
  const { status, tone, detail, underWay } = said();

  return (
    <section className="answer" aria-label={t("answer.label")}>
      <div className="answer-bar">
        <p className="answer-status" data-tone={tone} role="status">
          {status}
        </p>
        <span className="answer-detail">{detail}</span>
        {unverified && <UnverifiedMark />}
        {underWay && (
          <button type="button" className="button answer-end" onClick={onCancel}>
            {t("answer.cancel")}
          </button>
        )}
        {state.kind === "done" && (
          <>
            <Segmented
              className="answer-end"
              label={t("answer.sections")}
              value={view.section}
              options={[
                ["body", t("answer.bodySection")],
                ["headers", t("counted", { label: t("answer.headers"), amount: state.answer.headers.length })],
                ["timings", t("answer.timings")],
              ]}
              onChange={(section) => onView({ section })}
            />
            {state.answer.length > 0 && (
              <button type="button" className="icon-button" aria-label={t("answer.save")} title={t("answer.save")} disabled={saving.kind === "asking"} onClick={onSave}>
                <Icon name="save" />
              </button>
            )}
          </>
        )}
      </div>
      <Saved saving={saving} />
      {state.kind === "failed" && <Failed state={state} />}
      {state.kind === "done" && <Shown key={send} send={send} answer={state.answer} view={view} fontSize={fontSize} onView={onView} />}
    </section>
  );
}

function Saved({ saving }: { saving: Saving }) {
  const { t } = useTranslation("shell");
  switch (saving.kind) {
    case "none":
    case "asking":
      return null;
    case "saved":
      return (
        <p className="answer-note" role="status">
          {t("answer.saved", { file: saving.file })}
        </p>
      );
    case "failed":
      return (
        <p className="answer-problem" role="alert">
          {t("answer.notSaved", { detail: errorText(t, saving.error) })}
        </p>
      );
    default: {
      const unknown: never = saving;
      return unknown;
    }
  }
}

function Failed({ state: { error, timings } }: { state: Extract<SendStateItem, { kind: "failed" }> }) {
  const { t } = useTranslation("shell");
  const { text, detail } = sendErrorText(t, error);
  return (
    <Page label={t("answer.why")}>
      <div className="answer-problem" role="alert">
        <p>{text}</p>
        {detail !== null && <p className="answer-cause">{detail}</p>}
      </div>
      {timings.parts.length > 0 && <Times timings={timings} />}
    </Page>
  );
}

function Shown({ send, answer, view, fontSize, onView }: { send: number; answer: AnswerItem; view: AnswerView; fontSize: number; onView: (change: Partial<AnswerView>) => void }) {
  const { t } = useTranslation("shell");
  switch (view.section) {
    case "body":
      if (answer.rows === 0) return <p className="answer-empty">{t("answer.empty")}</p>;
      return <BodyView send={send} answer={answer} raw={view.raw} fontSize={fontSize} onRaw={(raw) => onView({ raw })} />;
    case "headers":
      return (
        <Page label={t("answer.headers")}>
          <Headers headers={answer.headers} />
        </Page>
      );
    case "timings":
      return (
        <Page label={t("answer.timings")}>
          <Timings answer={answer} />
        </Page>
      );
    default: {
      const unknown: never = view.section;
      return unknown;
    }
  }
}

/** What scrolls under the bar, by the keyboard too. */
function Page({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="answer-page" role="region" aria-label={label} tabIndex={0}>
      {children}
    </div>
  );
}

function Headers({ headers }: { headers: readonly HeaderItem[] }) {
  const { t } = useTranslation("shell");
  return (
    <table className="rows">
      <caption className="visually-hidden">{t("answer.headers")}</caption>
      <thead>
        <tr>
          <th scope="col" className="rows-name">
            {t("rows.name")}
          </th>
          <th scope="col">{t("rows.value")}</th>
        </tr>
      </thead>
      <tbody>
        {headers.map(({ name, value }, at) => (
          // A name can come more than once, and they never change places.
          <tr key={at}>
            <th scope="row" className="rows-fixed">
              {name}
            </th>
            <td className="rows-fixed">{value}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

type Fact = readonly [name: string, value: string];

function Facts({ facts }: { facts: readonly Fact[] }) {
  const id = useId();
  return (
    <dl className="facts">
      {facts.map(([name, value], at) => (
        <div key={`${id}-${at}`}>
          <dt>{name}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** How long each part took, the ones that happened. */
function Times({ timings: { parts, total } }: { timings: TimingsItem }) {
  const { t, i18n } = useTranslation("shell");
  const time = (milliseconds: number) => timeText(milliseconds, i18n.language);
  return <Facts facts={[...parts.map(({ phase, milliseconds }): Fact => [t(`answer.phases.${phase}`), time(milliseconds)]), [t("answer.total"), time(total)]]} />;
}

function Timings({ answer: { timings, version, received, length } }: { answer: AnswerItem }) {
  const { t, i18n } = useTranslation("shell");
  const reused = !timings.parts.some(({ phase }) => phase === "tcp");
  return (
    <>
      <Times timings={timings} />
      {reused && <p className="answer-note">{t("answer.reused")}</p>}
      <Facts
        facts={[
          [t("answer.version"), t("answer.versionOf", { version })],
          [t("answer.received"), sizeText(received, i18n.language)],
          [t("answer.length"), sizeText(length, i18n.language)],
        ]}
      />
    </>
  );
}
