import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type ImportedItem, type OpenapiChoicesItem, type PostmanItem_Serialize as PostmanItem, type SecretsGoItem, type SentItem } from "../bindings";
import { errorText, reasonText } from "../errorText";
import { choosing, chosenAtFirst, groupsOf, linesOf, sentByKind, type SentGroup } from "../postman";
import { FormDialog } from "./RequestDialogs";
import { Segmented } from "./Segmented";

/** What an OpenAPI is read as until the person says another thing. */
const FIRST_CHOICES: OpenapiChoicesItem = { folders: "tag", names: "summary", files: [] };

/** What the person said of what was read: how an OpenAPI is, and which requests of a browser's
 *  arrive. */
type Wanted = { choices: OpenapiChoicesItem; chosen: ReadonlySet<number> };

/** Brings what other programs have, and what an OpenAPI describes: first which files, and then what
 *  they have and what does not arrive, before anything is written. */
export function PostmanDialog({
  pasted,
  onImported,
  onCancel,
}: {
  /** What was read already, of a text that the person pasted: no file is asked for. */
  pasted: PostmanItem | null;
  onImported: (made: ImportedItem) => Promise<void>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const filesId = useId();
  const [files, setFiles] = useState("");
  const [read, setRead] = useState(pasted);
  const [now, setNow] = useState<Wanted>({ choices: FIRST_CHOICES, chosen: new Set() });
  const [reading, setReading] = useState(0);
  const [problem, setProblem] = useState<string | null>(null);
  const paths = linesOf(files);

  // The app has its secrets until then.
  const turn = useRef<number | null>(null);
  // What is still being read when nobody waits for it any more is forgotten when it arrives.
  const wanted = useRef(0);
  const forget = () => {
    wanted.current += 1;
    if (turn.current !== null) void commands.forgetPostman(turn.current);
    turn.current = null;
  };
  useEffect(() => forget, []);

  // What the person said last, and how what the app has now was read.
  const last = useRef(now);
  const readWith = useRef<OpenapiChoicesItem | null>(null);
  const want = (next: Wanted) => {
    last.current = next;
    setNow(next);
  };

  /** Reads the files. With an error, what was read before is still here. */
  const readAs = async (choices: OpenapiChoicesItem): Promise<PostmanItem | string | null> => {
    const asked = wanted.current;
    const result = await commands.readPostman([...paths], choices);
    if (asked !== wanted.current) {
      if (result.status === "ok") void commands.forgetPostman(result.data.turn);
      return null;
    }
    if (result.status === "error") return errorText(t, result.error);
    turn.current = result.data.turn;
    readWith.current = choices;
    return result.data;
  };
  const showAs = async ({ choices, chosen }: Wanted): Promise<string | null> => {
    const asked = wanted.current;
    let shown = read;
    if (readWith.current !== choices) {
      const again = await readAs(choices);
      if (again === null || typeof again === "string") return again;
      shown = again;
    }
    if (shown !== null && shown.sent.length > 0) {
      const result = await commands.choosePostman(turn.current ?? shown.turn, [...chosen]);
      if (asked !== wanted.current) return null;
      if (result.status === "error") return errorText(t, result.error);
      shown = result.data;
    }
    setRead(shown);
    return null;
  };
  // One after another: the app keeps only what it read last. One that was changed again before its
  // turn is not read.
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const change = (from: (last: Wanted) => Wanted) => {
    const next = from(last.current);
    want(next);
    setProblem(null);
    setReading((count) => count + 1);
    const asked = wanted.current;
    queue.current = queue.current.then(async () => {
      if (asked === wanted.current && last.current === next) setProblem(await showAs(next));
      setReading((count) => count - 1);
    });
  };

  if (read !== null) {
    return (
      <Preview
        read={read}
        now={now}
        reading={reading > 0}
        problem={problem}
        onChange={change}
        onImport={async (secrets) => {
          const result = await commands.importPostman(read.turn, [...now.chosen], secrets);
          if (result.status === "error") return errorText(t, result.error);
          await onImported(result.data);
          return null;
        }}
        onBack={
          pasted === null
            ? () => {
                forget();
                setProblem(null);
                setRead(null);
              }
            : null
        }
        onCancel={() => {
          if (pasted !== null) void commands.forgetPostman(pasted.turn);
          onCancel();
        }}
      />
    );
  }
  const chooseFiles = async () => {
    const result = await commands.choosePostmanFiles();
    if (result.status === "error") setProblem(errorText(t, result.error));
    else if (result.data.length > 0) {
      const chosen = result.data;
      setProblem(null);
      setFiles((now) => [...new Set([...linesOf(now), ...chosen])].join("\n"));
    }
  };
  return (
    <FormDialog
      key="files"
      title={t("postman.title")}
      description={t("postman.text")}
      size="md"
      confirm={t("postman.read")}
      ready={paths.length > 0}
      start={
        <button type="button" className="button dialog-start" onClick={() => void chooseFiles()}>
          {t("postman.choose")}
        </button>
      }
      onConfirm={async () => {
        setProblem(null);
        const first = await readAs(FIRST_CHOICES);
        if (first === null || typeof first === "string") return first;
        want({ choices: FIRST_CHOICES, chosen: chosenAtFirst(first.sent) });
        setRead(first);
        return null;
      }}
      onCancel={onCancel}
    >
      <div className="field">
        <label htmlFor={filesId}>{t("postman.files")}</label>
        <textarea id={filesId} className="input input-code" rows={5} data-autofocus spellCheck={false} value={files} onChange={(event) => setFiles(event.target.value)} />
        {problem !== null && (
          <p className="field-error" role="alert">
            {problem}
          </p>
        )}
      </div>
    </FormDialog>
  );
}

function Preview({
  read,
  now: { choices, chosen },
  reading,
  problem,
  onChange,
  onImport,
  onBack,
  onCancel,
}: {
  read: PostmanItem;
  now: Wanted;
  /** It is being read again, as the last choice says: nothing is written until it is shown. */
  reading: boolean;
  problem: string | null;
  onChange: (next: (last: Wanted) => Wanted) => void;
  onImport: (secrets: SecretsGoItem) => Promise<string | null>;
  /** To other files, if it came from some. */
  onBack: (() => void) | null;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const helpId = useId();
  const [secrets, setSecrets] = useState<SecretsGoItem>("keychain");
  const hasSecrets = read.environments.some((one) => one.secrets.length > 0);
  const isEmpty = read.environments.length === 0 && read.collections.every((one) => one.requests + one.folders === 0);
  const groups = groupsOf(t, reasonText, read.leftOut);
  return (
    <FormDialog
      key="preview"
      title={t("postman.title")}
      description={t("postman.previewText")}
      size="md"
      confirm={t("postman.import")}
      ready={!isEmpty && !reading && problem === null}
      start={
        onBack !== null && (
          <button type="button" className="button dialog-start" onClick={onBack}>
            {t("postman.back")}
          </button>
        )
      }
      onConfirm={() => onImport(secrets)}
      onCancel={onCancel}
    >
      {read.sent.length > 0 && <SentChoices sent={read.sent} chosen={chosen} onChoose={(places, arrive) => onChange((last) => ({ ...last, chosen: choosing(last.chosen, places, arrive) }))} />}
      {problem !== null && (
        <p className="field-error" role="alert">
          {problem}
        </p>
      )}
      <section className="import-part">
        <h3 className="import-title">{t("postman.comes")}</h3>
        {isEmpty ? (
          <p className="dialog-text">{t("postman.nothing")}</p>
        ) : (
          <ul className="import-list">
            {read.collections.map((one, index) => (
              <li key={index}>
                <span>{t("postman.collection", { name: one.name })}</span>
                <span className="field-help">{[t("postman.requests", { count: one.requests }), t("postman.folders", { count: one.folders })].join(" · ")}</span>
              </li>
            ))}
            {read.environments.map((one, index) => (
              <li key={index}>
                <span>{t("postman.environment", { name: one.name })}</span>
                <span className="field-help">
                  {[t("postman.variables", { count: one.variables }), ...(one.secrets.length > 0 ? [t("postman.secrets", { names: one.secrets.join(", ") })] : [])].join(" · ")}
                </span>
              </li>
            ))}
          </ul>
        )}
        {hasSecrets && !read.hasSecretsToKeep && <p className="field-help">{t("postman.secretsAsked")}</p>}
      </section>
      {read.forgotten.length > 0 && (
        <section className="import-part">
          <h3 className="import-title">{t("postman.forgotten")}</h3>
          <ul className="import-list">
            {read.forgotten.map(({ server, secrets }, index) => (
              <li key={index}>
                <span>{server}</span>
                <span className="field-help">{t("postman.forgottenCount", { count: secrets })}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {read.openapi !== null && <OpenapiChoices files={read.openapi.files} choices={choices} reading={reading} onChoose={(choices) => onChange((last) => ({ ...last, choices }))} />}
      {read.hasSecretsToKeep && (
        <section className="import-part">
          <h3 className="import-title">{t("postman.secretsGo")}</h3>
          <Segmented
            label={t("postman.secretsGo")}
            value={secrets}
            options={[
              ["keychain", t("postman.keychain")],
              ["nowhere", t("postman.nowhere")],
            ]}
            describedBy={helpId}
            onChange={setSecrets}
          />
          <p id={helpId} className="field-help">
            {t("postman.secretsHelp")}
          </p>
        </section>
      )}
      <section className="import-part">
        <h3 className="import-title">{t("postman.leftOut")}</h3>
        {groups.length === 0 && <p className="dialog-text">{t("postman.allArrives")}</p>}
        {groups.map(({ kind, items }) => (
          <details key={kind} className="import-group">
            <summary>{t("postman.counted", { what: t(`postman.kinds.${kind}`), count: items.length })}</summary>
            <ul className="import-list">
              {items.map((text, index) => (
                <li key={index}>{text}</li>
              ))}
            </ul>
          </details>
        ))}
        {read.noValue.length > 0 && <p className="field-help">{t("postman.noValue", { names: read.noValue.join(", ") })}</p>}
      </section>
    </FormDialog>
  );
}

/** What can be chosen of an OpenAPI. Its other files are only read with a yes to the ones that are
 *  shown: those can name more, which are asked for again. */
function OpenapiChoices({
  files,
  choices,
  reading,
  onChoose,
}: {
  files: readonly string[];
  choices: OpenapiChoicesItem;
  reading: boolean;
  onChoose: (choices: OpenapiChoicesItem) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <>
      {files.length > 0 && (
        <section className="import-part">
          <h3 className="import-title">{t("postman.otherFiles")}</h3>
          <p className="dialog-text">{t("postman.otherFilesText")}</p>
          <ul className="import-list">
            {files.map((file) => (
              <li key={file}>{file}</li>
            ))}
          </ul>
          <button type="button" className="button" disabled={reading} onClick={() => onChoose({ ...choices, files: [...choices.files, ...files] })}>
            {t("postman.readOtherFiles")}
          </button>
        </section>
      )}
      <section className="import-part">
        <h3 className="import-title">{t("postman.foldersBy")}</h3>
        <Segmented
          label={t("postman.foldersBy")}
          value={choices.folders}
          options={[
            ["tag", t("postman.byTag")],
            ["path", t("postman.byPath")],
          ]}
          onChange={(folders) => onChoose({ ...choices, folders })}
        />
      </section>
      <section className="import-part">
        <h3 className="import-title">{t("postman.namedBy")}</h3>
        <Segmented
          label={t("postman.namedBy")}
          value={choices.names}
          options={[
            ["summary", t("postman.bySummary")],
            ["operationId", t("postman.byOperationId")],
            ["address", t("postman.byAddress")],
          ]}
          onChange={(names) => onChoose({ ...choices, names })}
        />
      </section>
    </>
  );
}

/** Which requests of a browser's arrive, by kind or one by one. */
function SentChoices({ sent, chosen, onChoose }: { sent: readonly SentItem[]; chosen: ReadonlySet<number>; onChoose: (places: readonly number[], arrive: boolean) => void }) {
  const { t } = useTranslation("shell");
  return (
    <section className="import-part">
      <h3 className="import-title">{t("postman.sent")}</h3>
      {sentByKind(sent).map((group) => (
        <SentOfKind key={group.kind} group={group} sent={sent} chosen={chosen} onChoose={onChoose} />
      ))}
    </section>
  );
}

function SentOfKind({
  group: { kind, places },
  sent,
  chosen,
  onChoose,
}: {
  group: SentGroup;
  sent: readonly SentItem[];
  chosen: ReadonlySet<number>;
  onChoose: (places: readonly number[], arrive: boolean) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  // They can be thousands: they are only drawn to be seen.
  const [isOpen, setOpen] = useState(false);
  const count = places.filter((place) => chosen.has(place)).length;
  const name = t(`postman.sentKinds.${kind}`);
  return (
    <div>
      <div className="check-field">
        <input
          id={id}
          className="checkbox"
          type="checkbox"
          checked={count === places.length}
          ref={(box) => {
            if (box !== null) box.indeterminate = count > 0 && count < places.length;
          }}
          onChange={() => onChoose(places, count < places.length)}
        />
        <label htmlFor={id}>{t("postman.sentCount", { what: name, chosen: count, count: places.length })}</label>
      </div>
      <details className="import-group import-sent" onToggle={(event) => setOpen(event.currentTarget.open)}>
        <summary aria-label={t("postman.oneByOneOf", { what: name })}>{t("postman.oneByOne")}</summary>
        <ul className="import-list">
          {isOpen &&
            sent.map((one, place) => one.kind === kind && <SentOne key={place} one={one} isChosen={chosen.has(place)} onChoose={(arrive) => onChoose([place], arrive)} />)}
        </ul>
      </details>
    </div>
  );
}

function SentOne({ one, isChosen, onChoose }: { one: SentItem; isChosen: boolean; onChoose: (arrive: boolean) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  return (
    <li className="check-field">
      <input id={id} className="checkbox" type="checkbox" checked={isChosen} onChange={(event) => onChoose(event.target.checked)} />
      <label htmlFor={id}>{t("postman.sentOne", { method: one.method, name: one.name, server: one.server })}</label>
    </li>
  );
}
