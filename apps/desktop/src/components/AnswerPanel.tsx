import { type ReactNode, useId } from "react";
import { useTranslation } from "react-i18next";
import { sizeText, timeText } from "../amounts";
import type { AnswerItem_Serialize as AnswerItem, CaptureResultItem, CommandError_Serialize as CommandError, CutItem_Serialize as CutItem, HeaderItem, HopItem, SendStateItem_Serialize as SendStateItem, StreamItem_Serialize as StreamItem, TimingsItem } from "../bindings";
import { errorText, notTakenText, sendErrorText } from "../errorText";
import { type CommandId, shownKeys } from "../keymap";
import { type Tone, toneOf } from "../sends";
import type { RecentPaths } from "../useRecentPaths";
import { BodyView, type ShownAs } from "./BodyView";
import { UnverifiedMark } from "./EnvironmentPicker";
import { EventsView } from "./EventsView";
import { Icon, type IconName } from "./Icons";
import { Segmented } from "./Segmented";

type Section = "body" | "headers" | "captures" | "timings";

/** What of an answer is in sight: the tab keeps it from one answer to the next. */
export type AnswerView = {
  readonly section: Section;
  /** How the body is shown, when it can be. */
  readonly shownAs: ShownAs;
  /** The path of what is shown of a body that has them; empty for all of it. */
  readonly path: string;
  /** Of a stream, the text that a language model says in it, and not its events. */
  readonly joined: boolean;
};

export type Saving =
  | { readonly kind: "none" }
  /** The system's dialog is open, or the file is being written. */
  | { readonly kind: "asking" }
  | { readonly kind: "saved"; readonly file: string }
  | { readonly kind: "failed"; readonly error: CommandError };

type Said = {
  readonly status: string;
  readonly tone: Tone;
  /** What changes many times a second goes apart, not said aloud. */
  readonly detail: string;
  readonly underWay: boolean;
};

/** The way from an answer to the others of the same saved request. */
export type AnswerSteps = {
  /** `null`: there is none. */
  readonly onOlder: (() => void) | null;
  readonly onNewer: (() => void) | null;
  /** Shows all of them in the history. */
  readonly onAll: () => void;
};

/** What a request got: where the send is, and then its answer or why there is none. */
export function AnswerPanel({
  send,
  state,
  unverified,
  view,
  paths,
  saving,
  fontSize,
  note,
  steps,
  onView,
  onCancel,
  onSave,
}: {
  send: number;
  state: SendStateItem;
  /** Anybody could be the server: it is said for as long as the send is in sight. */
  unverified: boolean;
  view: AnswerView;
  /** The ones that its request was asked before. */
  paths: RecentPaths;
  saving: Saving;
  fontSize: number;
  /** What there is to say of where it comes from. */
  note: string | null;
  /** `null` for a request that is not saved: nothing says which others are its. */
  steps: AnswerSteps | null;
  onView: (change: Partial<AnswerView>) => void;
  onCancel: () => void;
  onSave: () => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const time = (milliseconds: number) => timeText(milliseconds, i18n.language);
  const size = (bytes: number) => sizeText(bytes, i18n.language);
  const events = (stream: StreamItem | null) => (stream === null ? [] : [t("counted", { label: t("answer.events"), amount: stream.count })]);

  const said = (): Said => {
    const going = (status: string, detail = ""): Said => ({ status, tone: "plain", detail, underWay: true });
    switch (state.kind) {
      case "preparing":
        return going(t("answer.preparing"));
      case "connecting":
        return going(t(`answer.phases.${state.phase}`));
      case "asking":
        return going(t("answer.asking"));
      case "waiting":
        return going(t("answer.phases.wait"));
      case "downloading":
        if (state.stream === null) return going(t("answer.phases.download"), size(state.received));
        return { ...going(`${state.status} ${state.reason}`.trim(), [...events(state.stream), size(state.stream.raw.length)].join(" · ")), tone: toneOf(state.status) };
      case "done": {
        const { status, reason, hops, took, length, stream } = state.answer;
        const followed = hops.length === 0 ? [] : [t("counted", { label: t("answer.redirects"), amount: hops.length })];
        return { status: `${status} ${reason}`.trim(), tone: toneOf(status), detail: [...followed, ...events(stream), time(took), size(length)].join(" · "), underWay: false };
      }
      case "failed":
        return { status: t(`answer.failedIn.${state.error.phase}`), tone: "bad", detail: time(state.took), underWay: false };
      case "cancelled":
        return { status: t("answer.cancelled"), tone: "plain", detail: "", underWay: false };
      default: {
        const unknown: never = state;
        return unknown;
      }
    }
  };
  const { status, tone, detail, underWay } = said();
  const captures = state.kind === "done" ? state.answer.captures : [];
  // The one before may have taken something, and this one nothing.
  const section = view.section === "captures" && captures.length === 0 ? "body" : view.section;

  return (
    // It takes the focus of what goes away from it (`AnswerSplit`).
    <section className="answer" aria-label={t("answer.label")} tabIndex={-1}>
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
              value={section}
              options={[
                ["body", t("answer.bodySection")],
                ["headers", t("counted", { label: t("answer.headers"), amount: state.answer.headers.length })],
                ...(captures.length === 0 ? [] : [["captures", t("counted", { label: t("answer.captures"), amount: captures.length })] as const]),
                ["timings", t("answer.timings")],
              ]}
              onChange={(section) => onView({ section })}
            />
            {state.answer.length > 0 && (
              <button type="button" className="icon-button" aria-label={t("answer.save")} title={t("answer.save")} aria-disabled={saving.kind === "asking"} onClick={onSave}>
                <Icon name="save" />
              </button>
            )}
          </>
        )}
        {steps !== null && !underWay && <Steps steps={steps} />}
      </div>
      {note !== null && (
        <p className="answer-note" role="status">
          {note}
        </p>
      )}
      {state.kind === "done" && state.answer.notFollowed !== null && (
        <p className="answer-note" role="status">
          {t(`answer.notFollowed.${state.answer.notFollowed}`)}
        </p>
      )}
      {state.kind === "done" && state.answer.cut !== null && <CutShort cut={state.answer.cut} />}
      <NotCaptured captures={captures} />
      <Saved saving={saving} />
      {state.kind === "failed" && <Failed state={state} />}
      {(state.kind === "done" || state.kind === "downloading") && (
        <Shown key={send} send={send} state={state} view={{ ...view, section }} paths={paths} fontSize={fontSize} onView={onView} />
      )}
    </section>
  );
}

function Steps({ steps: { onOlder, onNewer, onAll } }: { steps: AnswerSteps }) {
  const { t } = useTranslation("shell");
  // One that has nothing to do keeps the focus: who goes back and back stays in it at the end.
  const button = (command: CommandId, icon: IconName, label: string, act: (() => void) | null) => {
    const keys = shownKeys(command);
    return (
      <button type="button" className="icon-button" aria-label={label} title={keys === "" ? label : t("withShortcut", { label, shortcut: keys })} aria-disabled={act === null || undefined} onClick={() => act?.()}>
        <Icon name={icon} />
      </button>
    );
  };
  return (
    <div className="answer-steps">
      {button("older_response", "older", t("answer.older"), onOlder)}
      {button("newer_response", "newer", t("answer.newer"), onNewer)}
      {button("show_request_history", "history", t("answer.all"), onAll)}
    </div>
  );
}

/** The variables that this answer had nothing for: the next request that needs one is not sent. */
function NotCaptured({ captures }: { captures: readonly CaptureResultItem[] }) {
  const { t } = useTranslation("shell");
  const not = captures.flatMap(({ name, took }) => (took.kind === "notTaken" ? [{ name, why: took.why }] : []));
  const [first] = not;
  if (first === undefined) return null;
  return (
    <p className="answer-note answer-note-problem" role="alert">
      {not.length === 1 ? t("capture.notCaptured", { name: first.name, why: notTakenText(t, first.why) }) : t("capture.notCapturedAll", { names: not.map(({ name }) => name).join(", ") })}
    </p>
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

/** Why a stream has only what had come. */
function CutShort({ cut }: { cut: CutItem }) {
  const { t } = useTranslation("shell");
  if (cut.kind === "stopped") {
    return (
      <p className="answer-note" role="status">
        {t("answer.stopped")}
      </p>
    );
  }
  const { text, detail } = sendErrorText(t, cut.error);
  return (
    <div className="answer-problem" role="alert">
      <p>
        {text} {t("answer.cutShort")}
      </p>
      {detail !== null && <p className="answer-cause">{detail}</p>}
    </div>
  );
}

function Failed({ state: { error, timings, hops, took } }: { state: Extract<SendStateItem, { kind: "failed" }> }) {
  const { t } = useTranslation("shell");
  const { text, detail } = sendErrorText(t, error);
  return (
    <Page label={t("answer.why")}>
      <div className="answer-problem" role="alert">
        <p>{text}</p>
        {detail !== null && <p className="answer-cause">{detail}</p>}
      </div>
      <Hops hops={hops} took={took} />
      {timings.parts.length > 0 && <Times timings={timings} />}
    </Page>
  );
}

/** What there is of an answer: a stream is the same one here while it comes and once it has, so
 *  that nothing moves when it ends. */
function Shown({
  send,
  state,
  view,
  paths,
  fontSize,
  onView,
}: {
  send: number;
  state: Extract<SendStateItem, { kind: "done" | "downloading" }>;
  view: AnswerView;
  paths: RecentPaths;
  fontSize: number;
  onView: (change: Partial<AnswerView>) => void;
}) {
  const { t } = useTranslation("shell");
  const events = (stream: StreamItem) => (
    <EventsView
      send={send}
      stream={stream}
      coming={state.kind === "downloading"}
      wanted={view.shownAs === "raw" || view.shownAs === "bytes" ? view.shownAs : view.joined ? "joined" : "events"}
      fontSize={fontSize}
      onShown={(shown) => onView(shown === "raw" || shown === "bytes" ? { shownAs: shown } : { shownAs: "best", joined: shown === "joined" })}
    />
  );
  if (state.kind === "downloading") return state.stream === null ? null : events(state.stream);
  const { answer } = state;
  switch (view.section) {
    case "body":
      if (answer.stream !== null && answer.length > 0) return events(answer.stream);
      if (answer.rows === 0) return <p className="answer-empty">{t("answer.empty")}</p>;
      return (
        <BodyView
          send={send}
          answer={answer}
          shownAs={view.shownAs}
          path={view.path}
          paths={paths}
          fontSize={fontSize}
          onShownAs={(shownAs) => onView({ shownAs })}
          onPath={(path) => onView({ path })}
        />
      );
    case "headers":
      return (
        <Page label={t("answer.headers")}>
          <Headers headers={answer.headers} />
        </Page>
      );
    case "captures":
      return (
        <Page label={t("answer.captures")}>
          <Captures captures={answer.captures} />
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

/** What each variable got of the answer. */
function Captures({ captures }: { captures: readonly CaptureResultItem[] }) {
  const { t } = useTranslation("shell");
  return (
    <table className="rows">
      <caption className="visually-hidden">{t("answer.captures")}</caption>
      <thead>
        <tr>
          <th scope="col" className="rows-name">
            {t("rows.capture.variable")}
          </th>
          <th scope="col">{t("rows.value")}</th>
        </tr>
      </thead>
      <tbody>
        {captures.map(({ name, took }) => (
          <tr key={name}>
            <th scope="row" className="rows-fixed">
              {name}
            </th>
            <td className="rows-fixed">
              <Took took={took} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Took({ took }: { took: CaptureResultItem["took"] }) {
  const { t } = useTranslation("shell");
  switch (took.kind) {
    case "taken":
    case "hidden": {
      const note = took.kind === "hidden" ? t("variables.hidden") : took.text === "" ? t("variables.empty") : null;
      return (
        <>
          {note === null ? took.kind === "taken" && took.text : <span className="variable-note">{note}</span>}
          {took.found > 1 && <p className="field-help">{t("capture.firstOf", { amount: took.found })}</p>}
        </>
      );
    }
    case "notTaken":
      return <span className="variable-problem">{t("capture.nothing", { why: notTakenText(t, took.why) })}</span>;
    default: {
      const unknown: never = took;
      return unknown;
    }
  }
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

/** What was followed until the last request, which the parts below are of. */
function Hops({ hops, took }: { hops: readonly HopItem[]; took: number }) {
  const { t, i18n } = useTranslation("shell");
  if (hops.length === 0) return null;
  const total = timeText(took, i18n.language);
  return (
    <>
      <table className="rows">
        <caption className="rows-caption">{t("answer.redirects")}</caption>
        <thead>
          <tr>
            <th scope="col" className="rows-kind">
              {t("answer.hopStatus")}
            </th>
            <th scope="col">{t("answer.hopTo")}</th>
            <th scope="col" className="rows-kind">
              {t("answer.hopTime")}
            </th>
          </tr>
        </thead>
        <tbody>
          {hops.map(({ status, method, address, elsewhere, took }, at) => (
            // They never change places.
            <tr key={at}>
              <td className="rows-fixed">{status}</td>
              <td className="rows-fixed">
                {method} {address}
                {elsewhere && <p className="field-help">{t("answer.hopElsewhere")}</p>}
              </td>
              <td className="rows-fixed">{timeText(took, i18n.language)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="answer-note">{t("answer.hopsTook", { time: total })}</p>
    </>
  );
}

/** How long each part took, the ones that happened. */
function Times({ timings: { parts, total } }: { timings: TimingsItem }) {
  const { t, i18n } = useTranslation("shell");
  const time = (milliseconds: number) => timeText(milliseconds, i18n.language);
  return <Facts facts={[...parts.map(({ phase, milliseconds }): Fact => [t(`answer.phases.${phase}`), time(milliseconds)]), [t("answer.total"), time(total)]]} />;
}

function Timings({ answer: { timings, hops, took, version, received, length } }: { answer: AnswerItem }) {
  const { t, i18n } = useTranslation("shell");
  const reused = !timings.parts.some(({ phase }) => phase === "tcp");
  return (
    <>
      <Hops hops={hops} took={took} />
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
