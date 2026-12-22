import { useTranslation } from "react-i18next";
import { sizeText, timeText } from "../amounts";
import type { SendStateItem } from "../bindings";
import { sendErrorText } from "../errorText";
import { BodyView } from "./BodyView";

/** What a request got: where the send is, and then its answer or why there is none. */
export function AnswerPanel({ send, state, fontSize, onCancel }: { send: number; state: SendStateItem; fontSize: number; onCancel: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const time = (milliseconds: number) => timeText(milliseconds, i18n.language);
  const size = (bytes: number) => sizeText(bytes, i18n.language);

  /** What is said of the state; what changes many times a second goes apart, not said aloud. */
  const said = (): { readonly status: string; readonly detail: string; readonly underWay: boolean } => {
    switch (state.kind) {
      case "preparing":
        return { status: t("answer.preparing"), detail: "", underWay: true };
      case "connecting":
        return { status: t(`answer.${state.phase}`), detail: "", underWay: true };
      case "waiting":
        return { status: t("answer.waiting"), detail: "", underWay: true };
      case "downloading":
        return { status: t("answer.downloading"), detail: size(state.received), underWay: true };
      case "done": {
        const { status, reason, milliseconds, length } = state.answer;
        return { status: `${status} ${reason}`.trim(), detail: `${time(milliseconds)} · ${size(length)}`, underWay: false };
      }
      case "failed":
        return { status: t("answer.failed"), detail: time(state.milliseconds), underWay: false };
      case "cancelled":
        return { status: t("answer.cancelled"), detail: "", underWay: false };
      default: {
        const unknown: never = state;
        return unknown;
      }
    }
  };
  const { status, detail, underWay } = said();
  const problem = state.kind === "failed" ? sendErrorText(t, state.error) : null;

  return (
    <section className="answer" aria-label={t("answer.label")}>
      <div className="answer-bar">
        <p className="answer-status" role="status">
          {status}
        </p>
        <span className="answer-detail">{detail}</span>
        {underWay && (
          <button type="button" className="button answer-cancel" onClick={onCancel}>
            {t("answer.cancel")}
          </button>
        )}
      </div>
      {problem !== null && (
        <div className="answer-problem" role="alert">
          <p>{problem.text}</p>
          {problem.detail !== null && <p className="answer-cause">{problem.detail}</p>}
        </div>
      )}
      {state.kind === "done" &&
        (state.answer.rows > 0 ? (
          <BodyView key={send} send={send} answer={state.answer} fontSize={fontSize} />
        ) : (
          <p className="answer-empty">{t("answer.empty")}</p>
        ))}
    </section>
  );
}
