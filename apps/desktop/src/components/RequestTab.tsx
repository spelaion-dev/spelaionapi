import { Channel } from "@tauri-apps/api/core";
import { type FormEvent, type KeyboardEvent, memo, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useTranslation } from "react-i18next";
import { decoded, pathNames, type Row, withAddress, withoutParameter, withParameter } from "../address";
import { type AskedSendItem_Serialize as AskedSendItem, commands, type CommandError_Serialize as CommandError, type ExampleItem_Serialize as ExampleItem, type FileNowItem_Serialize as FileNowItem, type PastId, type SendStateItem_Serialize as SendStateItem } from "../bindings";
import {
  AUTH_KINDS,
  type AuthKind,
  BODY_KINDS,
  type BodyKind,
  type Draft,
  type DraftAuth,
  type DraftBody,
  draftItem,
  folderOf,
  hasBody,
  isCurl,
  isText,
  isWritten,
  METHODS,
  withField,
  withHeader,
  withoutField,
  withoutHeader,
  withoutPart,
  withPart,
  type Written,
} from "../drafts";
import { whenText } from "../amounts";
import type { AnswerPlace } from "../answerPlace";
import { errorText, fileProblemText } from "../errorText";
import { type RequestCommand, shownKeys } from "../keymap";
import type { RowsKind } from "../rowsText";
import { type Ask, askOf, isGot, NOTHING, type SendCommands, type SendView, TabSends, underWay } from "../sends";
import { withPartFiles, withRowMoved } from "../tables";
import { useBeside } from "../useBeside";
import type { Environments } from "../useEnvironments";
import { useExamples } from "../useExamples";
import { useRecentPaths } from "../useRecentPaths";
import { AnswerPanel, type AnswerView, type Saving } from "./AnswerPanel";
import { type Alone, type AnswerLayout, AnswerSplit } from "./AnswerSplit";
import { AuthSection } from "./AuthSection";
import { CodeEditor, type EditorHandle, type EditorPreferences } from "./CodeEditor";
import { PastedNotice } from "./CurlDialogs";
import { type EnvironmentActions, EnvironmentPicker } from "./EnvironmentPicker";
import { ExamplesSection } from "./ExamplesSection";
import { FileField } from "./FileField";
import { OptionsSection } from "./OptionsSection";
import { HeadersGiven, RequestPreview } from "./RequestPreview";
import { PartsTable, PathTable, RowsTable } from "./RowsTable";
import { RowsText } from "./RowsText";
import { Segmented } from "./Segmented";
import type { SendAnswer } from "./SendDialogs";
import { UsedVariables } from "./UsedVariables";
import { VariableField } from "./VariableField";

type Answered = { readonly status: "ok"; readonly data: AskedSendItem } | { readonly status: "error"; readonly error: CommandError };
const answered = (result: Answered) => (result.status === "ok" ? result.data : { error: result.error });

const CORE: SendCommands = {
  start: async () => {
    const result = await commands.newSend();
    return result.status === "ok" ? result.data : { error: result.error };
  },
  send: async (send, draft, told) => {
    // The generated type of a channel is of what the core reads, and this one it writes, with
    // every field.
    const states: Parameters<typeof commands.sendRequest>[2] = new Channel();
    states.onmessage = (state) => told(state as SendStateItem);
    return answered(await commands.sendRequest(send, draft, states));
  },
  answerSecrets: async (send, typed) => answered(await commands.answerSecrets(send, typed)),
  confirm: async (send) => answered(await commands.confirmSend(send)),
  answerRoute: (send, number, answer) => void commands.answerRoute(send, number, answer),
  cancel: async (send) => {
    const result = await commands.cancelSend(send);
    return result.status === "ok" && result.data;
  },
  forget: (send) => void commands.forgetSend(send),
};

/** What the app's commands ask of a tab. */
export type TabHandle = {
  readonly run: (command: RequestCommand) => void;
  /** Whether it would do something now. */
  readonly can: (command: RequestCommand) => boolean;
  /** Answers what its send asks. */
  readonly answer: (answer: SendAnswer) => void;
  /** The person trusted what its send was refused for. */
  readonly reviewed: () => void;
};

type Section = "parameters" | "headers" | "auth" | "body" | "options" | "variables" | "preview" | "examples";

/** The send whose answer has a body to save, if there is one. */
function savable(view: SendView): number | null {
  return view.kind === "sent" && view.state.kind === "done" && view.state.answer.length > 0 ? view.send : null;
}

/** The send whose answer can be an example, if there is one: one that the tab just got, whole. */
function keepable(view: SendView): number | null {
  return isGot(view) && view.kind === "sent" && view.state.kind === "done" && view.state.answer.stream === null ? view.send : null;
}

/** Whether what is wrong is in the address. */
function isOfAddress(error: CommandError): boolean {
  if (error.kind !== "notSent") return false;
  switch (error.problem.kind) {
    case "notAddress":
    case "credentialsInAddress":
    case "braces":
    case "noBaseUrl":
    case "serverInPath":
      return true;
    case "notMethod":
    case "notHeaderName":
    case "notHeaderValue":
    case "headerOfTheBody":
    case "noPathValue":
    case "dotsInPath":
    // These can be anywhere in the request.
    case "variable":
    case "variableInName":
    case "notMadeUp":
    case "madeUpHere":
    case "tooMuchMadeUp":
    case "mistyped":
    case "twoCredentials":
    case "colonInUser":
    case "noKeyName":
    case "keyInHeader":
    case "notForAws":
    case "bodyFile":
    case "typeOfParts":
    case "noTime":
    case "notTrusted":
    case "credentialElsewhere":
      return false;
    default: {
      const unknown: never = error.problem;
      return unknown;
    }
  }
}

/** An open request: its method and address, its parameters, headers and body, and what it got.
 *  It stays in the page while another tab is in front, so its editor keeps its cursor and its
 *  undo. */
export const RequestTab = memo(function RequestTab({
  draft,
  active,
  preferences,
  environments,
  environmentActions,
  change,
  notSaved,
  onReload,
  onWrite,
  onHandle,
  onAsk,
  onReview,
  onPasteCurl,
  onCloseNotice,
  onShowSent,
  files,
  onKeepExample,
  onDeleteExample,
  answerLayout,
  onAnswerSize,
}: {
  draft: Draft;
  active: boolean;
  preferences: EditorPreferences;
  /** Where it is sent; `null` while it is not known, and then nothing is. */
  environments: Environments | null;
  environmentActions: EnvironmentActions;
  /** What its file is now, when it is not what the tab was given. */
  change: FileNowItem | null;
  /** Why it was not saved, the last time that it was asked for. */
  notSaved: string | null;
  /** Shows what the file of its request says, whatever is written here. */
  onReload: (request: string) => void;
  onWrite: (id: number, write: (now: Written) => Partial<Written>) => void;
  onHandle: (id: number, handle: TabHandle | null) => void;
  /** Its send asks something, or with `null` nothing any more. */
  onAsk: (id: number, ask: Ask | null) => void;
  /** Its send was refused until the review `review` is said yes to. */
  onReview: (id: number, review: number) => void;
  /** A whole cURL command was pasted in the address. */
  onPasteCurl: (id: number, text: string) => void;
  onCloseNotice: (id: number, notice: "pasted" | "missing") => void;
  /** Shows what its saved request sent, in the history. */
  onShowSent: (id: number) => void;
  /** The saved requests as they were read last: another one each time. */
  files: unknown;
  /** Keeps the answer of the send `send` as an example of its saved request. */
  onKeepExample: (request: string, send: number) => void;
  onDeleteExample: (request: string, example: ExampleItem) => void;
  answerLayout: AnswerLayout;
  /** Keeps what an answer has of its tab in `place`, in percent. */
  onAnswerSize: (place: AnswerPlace, percent: number) => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const [view, setView] = useState<SendView>(NOTHING);
  const [chosenSection, setSection] = useState<Section>("parameters");
  /** Whether its tables are written as text. */
  const [asText, setAsText] = useState(false);
  const [answerView, setAnswerView] = useState<AnswerView>({ section: "body", shownAs: "best", path: "", joined: false });
  const [alone, setAlone] = useState<Alone>(null);
  const [saving, setSaving] = useState<Saving>({ kind: "none" });
  const [notChosen, setNotChosen] = useState<CommandError | null>(null);
  const sends = useRef<TabSends | null>(null);
  sends.current ??= new TabSends(CORE, (next) => {
    setView(next);
    if (next.kind === "asked") setSaving({ kind: "none" });
  });
  // Its answer goes with the tab.
  useEffect(() => () => sends.current?.forget(), []);

  const { id, method, address, query, path, headers, auth, body, redirects, nextRow, place, past } = draft;
  const request = place.kind === "saved" ? place.request : null;
  // Only a saved request has them, and its file can be gone.
  const section = chosenSection === "examples" && request === null ? "parameters" : chosenSection;
  const examples = useExamples(request, files, active);
  const paths = useRecentPaths(request, view.kind === "sent");
  const recall = (find: () => Promise<PastId | null>) =>
    void sends.current?.recall(async () => {
      const past = await find();
      if (past === null) return null;
      const result = await commands.recallPast(past);
      return result.status === "ok" ? result.data : { error: result.error };
    });
  const pastId = past?.id ?? null;
  useEffect(() => {
    if (pastId !== null) recall(async () => pastId);
  }, [pastId]);
  const showExample = (own: string) => {
    if (request === null) return;
    // Who shows it wants to see it.
    setAlone((now) => (now === "request" ? null : now));
    void sends.current?.recall(async () => {
      const result = await commands.seeExample(request, own);
      return result.status === "ok" ? result.data : { error: result.error };
    });
  };
  /** Keeps the answer in sight as an example, when it can be one. */
  const keepExample = (): (() => void) | null => {
    const got = keepable(view);
    return request === null || got === null ? null : () => onKeepExample(request, got);
  };
  const example = view.kind === "sent" ? (view.example ?? null) : null;
  const beside = useBeside(request, view);
  /** What the tab got before it went to one of the history. */
  const got = sends.current.gotBefore();
  /** Whether the answer after the one in sight is the one that the tab got, which the core has
   *  whole: also when the history does not have it. */
  const isGotNext = (newer: PastId | null) => got !== null && (newer === null || newer === beside.idOf(got));
  const canGo = { older: !underWay(view) && beside.older !== null, newer: !underWay(view) && (got !== null || beside.newer !== null) };
  const goOlder = () => recall(async () => (await beside.read()).older);
  const goNewer = async () => {
    const { newer } = await beside.read();
    if (isGotNext(newer)) sends.current?.back();
    else recall(async () => newer);
  };
  // A file can have a method that the page does not offer.
  const methods = METHODS.some((one) => one === method) ? METHODS : [method, ...METHODS];
  const hasEditor = isText(body.kind) && !body.fromFile;
  const write = (change: (now: Written) => Partial<Written>) => onWrite(id, change);
  const writeBody = (change: Partial<DraftBody>) => write((now) => ({ body: { ...now.body, ...change } }));
  const writeAuth = (change: Partial<DraftAuth>) => write((now) => ({ auth: { ...now.auth, ...change } }));
  /** What there is to say of an answer of the history. */
  const pastNote = (): string | null => {
    if (view.kind !== "sent" || view.past === undefined) return null;
    const { past } = view;
    const when = whenText(past.at, i18n.language);
    const sentIn = past.environment === null ? t("history.sentAt", { when }) : t("history.sentIn", { when, environment: past.environment });
    return past.kept === "whole" ? sentIn : `${sentIn} ${t(`history.kept.${past.kept}`)}`;
  };
  /** Asks for a file, and gives `write` the name that this request has for it. */
  const chooseFile = async (named: (file: string) => void) => {
    setNotChosen(null);
    const result = await commands.chooseBodyFile(folderOf(place));
    if (result.status === "error") setNotChosen(result.error);
    else if (result.data !== null) named(result.data);
  };

  /** Asks for the files of a part: the ones after the first are other parts of the same name. */
  const choosePartFiles = async (part: number) => {
    setNotChosen(null);
    const result = await commands.choosePartFiles(folderOf(place));
    if (result.status === "error") setNotChosen(result.error);
    else write((now) => withPartFiles(now, part, result.data));
  };

  const asking = askOf(view);
  useEffect(() => {
    if (asking === null) return;
    onAsk(id, asking);
    return () => onAsk(id, null);
  }, [id, asking, onAsk]);
  const refusedFor = view.kind === "refused" && view.error.kind === "notTrusted" ? view.error.review : null;
  useEffect(() => {
    if (refusedFor !== null) onReview(id, refusedFor);
  }, [id, refusedFor, onReview]);
  const picker = useRef<HTMLButtonElement>(null);
  const editor = useRef<EditorHandle>(null);

  const item = draftItem(draft, environments?.state.active ?? null);
  const after = view.kind === "sent" ? view.state.kind : view.kind;
  const send = () => {
    if (environments === null || underWay(view)) return;
    // Who sends it wants to see what it gets.
    setAlone((now) => (now === "request" ? null : now));
    void sends.current?.send(item);
  };
  const answer = (given: SendAnswer) => {
    switch (given.kind) {
      case "secrets":
        return void sends.current?.answerSecrets(given.typed);
      case "route":
        return sends.current?.answerRoute(given.number, given.answer);
      case "yes":
        return void sends.current?.confirm();
      case "no":
        return sends.current?.dismiss();
      default: {
        const unknown: never = given;
        return unknown;
      }
    }
  };
  const cancel = () => void sends.current?.cancel();
  const save = async () => {
    const asked = savable(view);
    if (asked === null || saving.kind === "asking") return;
    setSaving({ kind: "asking" });
    const result = await commands.saveBody(asked);
    // Another answer may be here by then.
    if (savable(latest.current.view) !== asked) return;
    if (result.status === "error") setSaving({ kind: "failed", error: result.error });
    else setSaving(result.data === null ? { kind: "none" } : { kind: "saved", file: result.data });
  };
  const run = (command: RequestCommand) => {
    switch (command) {
      case "send_request":
        return send();
      case "cancel_request":
        return cancel();
      case "save_response":
        return void save();
      case "save_example":
        return keepExample()?.();
      case "format_body":
        // The editor is there, and in sight, before it is asked.
        flushSync(() => {
          setSection("body");
          setAlone((now) => (now === "answer" ? null : now));
        });
        return void editor.current?.layOut();
      case "choose_environment":
        return picker.current?.click();
      case "only_request":
        return setAlone((now) => (now === "request" ? null : "request"));
      case "only_response":
        return setAlone((now) => (now === "answer" ? null : "answer"));
      case "older_response":
        return canGo.older ? goOlder() : undefined;
      case "newer_response":
        return canGo.newer ? void goNewer() : undefined;
      default: {
        const unknown: never = command;
        return unknown;
      }
    }
  };
  const can = (command: RequestCommand): boolean => {
    switch (command) {
      case "send_request":
        return !underWay(view) && environments !== null;
      case "cancel_request":
        return underWay(view);
      case "save_response":
        return savable(view) !== null;
      case "save_example":
        return keepExample() !== null;
      case "format_body":
        return hasEditor && body.kind !== "text" && body.text.trim() !== "";
      case "choose_environment":
        return environments !== null;
      case "only_request":
      case "only_response":
        return view.kind === "sent";
      case "older_response":
        return canGo.older;
      case "newer_response":
        return canGo.newer;
      default: {
        const unknown: never = command;
        return unknown;
      }
    }
  };
  const latest = useRef({ run, can, answer, view });
  latest.current = { run, can, answer, view };
  useEffect(() => {
    onHandle(id, { run: (command) => latest.current.run(command), can: (command) => latest.current.can(command), answer: (given) => latest.current.answer(given), reviewed: () => sends.current?.reviewed() });
    return () => onHandle(id, null);
  }, [id, onHandle]);

  const onSubmit = (event: FormEvent) => {
    event.preventDefault();
    send();
  };
  const onLineKey = (event: KeyboardEvent) => {
    // A key that is held down asks once.
    if (event.key === "Enter" && event.repeat) event.preventDefault();
  };

  const names = pathNames(address);
  const count = (rows: readonly Row[]) => rows.filter((row) => row.enabled && isWritten(row)).length;
  const counted = (label: string, amount: number) => (amount === 0 ? label : t("counted", { label, amount }));
  const kind = t(`request.kinds.${body.kind}`);
  const sections: readonly (readonly [Section, string])[] = [
    ["parameters", counted(t("request.parameters"), names.length + count(query))],
    ["headers", counted(t("request.headers"), count(headers))],
    ["auth", auth.kind === "inherit" ? t("request.auth") : t("request.authWith", { kind: t(`auth.kinds.${auth.kind}`) })],
    ["body", hasBody(body) ? t("request.bodyWith", { kind }) : t("request.body")],
    ["options", t("request.options")],
    ["variables", t("request.variables")],
    ["preview", t("request.preview")],
    ...(request === null ? [] : [["examples", counted(t("examples.section"), examples.kind === "read" ? examples.found.examples.length : 0)] as const]),
  ];
  /** How the table of the section in front is edited, when it has one. */
  const howEdited = (
    <Segmented
      label={t("rows.editedAs")}
      value={asText ? "text" : "table"}
      options={[
        ["table", t("rows.asTable")],
        ["text", t("rows.asText")],
      ]}
      onChange={(as) => setAsText(as === "text")}
    />
  );
  const textOf = (kind: RowsKind) => <RowsText key={kind} kind={kind} now={draft} preferences={preferences} onWrite={write} />;
  const moveIn = (kind: RowsKind) => (row: number, to: number) => write((now) => withRowMoved(now, kind, row, to));
  const sendKeys = shownKeys("send_request");
  const wrongAddress = view.kind === "refused" && isOfAddress(view.error);

  return (
    <section id={`tab-panel-${id}`} className="tab-panel" role="tabpanel" aria-labelledby={`tab-${id}`} hidden={!active}>
      {change !== null && place.kind === "saved" && (
        <div className="request-notice" role="status">
          <span>{change.kind === "broken" ? t("request.file.broken", { detail: fileProblemText(t, change.problem) }) : t(`request.file.${change.kind}`)}</span>
          {change.kind === "another" && (
            <button type="button" className="button" onClick={() => onReload(place.request)}>
              {t("request.file.reload")}
            </button>
          )}
        </div>
      )}
      {notSaved !== null && (
        <p className="request-notice request-notice-error" role="alert">
          {t("request.notSaved", { detail: notSaved })}
        </p>
      )}
      {draft.missing.length > 0 && (
        <div className="request-notice" role="status">
          <span>{t(past === null ? "request.missing" : "history.missing", { names: draft.missing.join(", ") })}</span>
          <button type="button" className="button" onClick={() => onCloseNotice(id, "missing")}>
            {t("dialog.close")}
          </button>
        </div>
      )}
      {past?.withoutBody === true && (
        <p className="request-notice" role="status">
          {t("history.withoutBody")}
        </p>
      )}
      {draft.pasted !== null && <PastedNotice report={draft.pasted} onClose={() => onCloseNotice(id, "pasted")} />}
      <form className="request-line" onSubmit={onSubmit} onKeyDown={onLineKey}>
        <select
          className="input request-method"
          aria-label={t("request.method")}
          value={method}
          onChange={(event) => {
            const { value } = event.target;
            write(() => ({ method: value }));
          }}
        >
          {methods.map((one) => (
            <option key={one} value={one}>
              {one}
            </option>
          ))}
        </select>
        <VariableField
          inputMode="url"
          className="input request-address"
          data-autofocus
          aria-label={t("request.address")}
          aria-invalid={wrongAddress}
          aria-describedby={wrongAddress ? `refused-${id}` : undefined}
          placeholder={t("request.addressExample")}
          value={address}
          read={decoded}
          onChange={(value) => write((now) => withAddress(now, value))}
          onPaste={(event) => {
            const text = event.clipboardData.getData("text/plain");
            if (!isCurl(text)) return;
            event.preventDefault();
            onPasteCurl(id, text);
          }}
        />
        <EnvironmentPicker environments={environments} button={picker} actions={environmentActions} />
        <button
          type="submit"
          className="button button-primary"
          title={sendKeys === "" ? undefined : t("withShortcut", { label: t("request.send"), shortcut: sendKeys })}
          // Not turned off: who pressed it stays on it while the send is under way.
          aria-disabled={underWay(view) || environments === null}
        >
          {t("request.send")}
        </button>
      </form>
      {view.kind === "refused" && (
        <p id={`refused-${id}`} className="field-error request-refused" role="alert">
          <span>{errorText(t, view.error)}</span>
          {refusedFor !== null && (
            <button type="button" className="button" onClick={() => onReview(id, refusedFor)}>
              {t("folders.review")}
            </button>
          )}
        </p>
      )}
      <AnswerSplit
        alone={view.kind === "sent" ? alone : null}
        layout={answerLayout}
        onSize={onAnswerSize}
        request={
          <>
            <div className="request-bar">
              <Segmented label={t("request.sections")} value={section} options={sections} onChange={setSection} />
              {(section === "parameters" || section === "headers") && howEdited}
              {section === "auth" && (
                <select className="input request-kind" aria-label={t("auth.kind")} value={auth.kind} onChange={(event) => writeAuth({ kind: event.target.value as AuthKind })}>
                  {AUTH_KINDS.map((one) => (
                    <option key={one} value={one}>
                      {t(`auth.kinds.${one}`)}
                    </option>
                  ))}
                </select>
              )}
              {section === "body" && (
                <div className="request-body-kind">
                  {isText(body.kind) && (
                    <Segmented
                      label={t("request.bodyFrom")}
                      value={body.fromFile ? "file" : "here"}
                      options={[
                        ["here", t("request.bodyHere")],
                        ["file", t("request.bodyInFile")],
                      ]}
                      onChange={(from) => writeBody({ fromFile: from === "file" })}
                    />
                  )}
                  {(body.kind === "form" || body.kind === "multipart") && howEdited}
                  <select className="input request-kind" aria-label={t("request.bodyKind")} value={body.kind} onChange={(event) => writeBody({ kind: event.target.value as BodyKind })}>
                    {BODY_KINDS.map((one) => (
                      <option key={one} value={one}>
                        {t(`request.kinds.${one}`)}
                      </option>
                    ))}
                  </select>
                </div>
              )}
            </div>
            {section === "parameters" && (
              <div className="request-section">
                {names.length > 0 && <PathTable names={names} values={path} onChange={(name, value) => write((now) => ({ path: { ...now.path, [name]: value } }))} />}
                {asText ? (
                  textOf("parameter")
                ) : (
                  <RowsTable
                    kind="parameter"
                    rows={query}
                    nextRow={nextRow}
                    onChange={(row, change) => write((now) => withParameter(now, row, change))}
                    onRemove={(row) => write((now) => withoutParameter(now, row))}
                    onMove={moveIn("parameter")}
                  />
                )}
              </div>
            )}
            {section === "headers" && (
              <div className="request-section">
                {place.kind === "saved" && place.credentials.length > 0 && <p className="request-warning">{t("request.credentials", { names: place.credentials.join(", ") })}</p>}
                {asText ? (
                  textOf("header")
                ) : (
                  <RowsTable
                    kind="header"
                    rows={headers}
                    nextRow={nextRow}
                    onChange={(row, change) => write((now) => withHeader(now, row, change))}
                    onRemove={(row) => write((now) => withoutHeader(now, row))}
                    onMove={moveIn("header")}
                  />
                )}
                {active && environments !== null && <HeadersGiven draft={item} environments={environments} after={after} />}
              </div>
            )}
            {section === "auth" && <AuthSection auth={auth} folder={folderOf(place)} onChange={writeAuth} />}
            {section === "options" && <OptionsSection redirects={redirects} times={draft.times} folder={folderOf(place)} onRedirects={(redirects) => write(() => ({ redirects }))} onTimes={(times) => write(() => ({ times }))} />}
            {section === "variables" && active && environments !== null && <UsedVariables draft={item} environments={environments} />}
            {section === "preview" && active && environments !== null && <RequestPreview draft={item} environments={environments} after={after} />}
            {section === "examples" && request !== null && (
              <div className="request-section">
                <ExamplesSection examples={examples} onShow={showExample} onDelete={(one) => onDeleteExample(request, one)} />
              </div>
            )}
            {section === "body" && notChosen !== null && (
              <p className="field-error request-refused" role="alert">
                {errorText(t, notChosen)}
              </p>
            )}
            {section === "body" && body.kind === "none" && <p className="request-section answer-empty">{t("request.noBody")}</p>}
            {section === "body" && body.kind === "form" && (
              <div className="request-section">
                {asText ? (
                  textOf("field")
                ) : (
                  <RowsTable
                    kind="field"
                    rows={body.fields}
                    nextRow={nextRow}
                    onChange={(row, change) => write((now) => withField(now, row, change))}
                    onRemove={(row) => write((now) => withoutField(now, row))}
                    onMove={moveIn("field")}
                  />
                )}
              </div>
            )}
            {section === "body" && body.kind === "multipart" && (
              <div className="request-section">
                {asText ? (
                  textOf("part")
                ) : (
                  <PartsTable
                    parts={body.parts}
                    nextRow={nextRow}
                    onChange={(row, change) => write((now) => withPart(now, row, change))}
                    onRemove={(row) => write((now) => withoutPart(now, row))}
                    onMove={moveIn("part")}
                    onChoose={(row) => void choosePartFiles(row)}
                  />
                )}
              </div>
            )}
            {section === "body" && (body.kind === "file" || (isText(body.kind) && body.fromFile)) && (
              <div className="request-section request-file">
                <FileField
                  label={t("request.bodyFile")}
                  choose={t("request.chooseFile")}
                  takesVariables
                  value={body.file}
                  describedBy={`body-file-${id}`}
                  onChange={(file) => writeBody({ file })}
                  onChoose={() => void chooseFile((file) => writeBody({ file }))}
                />
                <p id={`body-file-${id}`} className="field-help">
                  {t(folderOf(place) === null ? "request.fileWhole" : "request.fileFrom")} {body.kind === "file" && t("request.fileType")}
                </p>
              </div>
            )}
            <div className="request-editor" hidden={section !== "body" || !hasEditor}>
              <CodeEditor
                key={draft.reading}
                ref={editor}
                label={t("request.bodyEditor", { kind })}
                language={isText(body.kind) ? body.kind : "text"}
                takesVariables={body.variables}
                initial={body.text}
                preferences={preferences}
                onChange={(text) => writeBody({ text })}
              />
            </div>
          </>
        }
        answer={
          view.kind === "sent" ? (
            <AnswerPanel
              send={view.send}
              state={view.state}
              unverified={view.unverified}
              view={answerView}
              paths={paths}
              saving={saving}
              fontSize={preferences.fontSize}
              note={pastNote()}
              example={example}
              steps={request === null || example !== null ? null : { onOlder: canGo.older ? goOlder : null, onNewer: canGo.newer ? () => void goNewer() : null, onAll: () => onShowSent(id) }}
              onView={(change) => setAnswerView((now) => ({ ...now, ...change }))}
              onCancel={cancel}
              onSave={() => void save()}
              onKeep={keepExample()}
              onLeave={() => sends.current?.leave()}
            />
          ) : null
        }
      />
    </section>
  );
});
