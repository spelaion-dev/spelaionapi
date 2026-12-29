import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type ImportedItem, type OpenapiChoicesItem, type PostmanItem_Serialize as PostmanItem, type SecretsGoItem } from "../bindings";
import { errorText, reasonText } from "../errorText";
import { groupsOf, linesOf } from "../postman";
import { FormDialog } from "./RequestDialogs";
import { Segmented } from "./Segmented";

/** What an OpenAPI is read as until the person says another thing. */
const FIRST_CHOICES: OpenapiChoicesItem = { folders: "tag", names: "summary", files: [] };

/** Brings collections and environments of other programs, and what an OpenAPI describes: first which
 *  files, and then what they have and what does not arrive, before anything is written. */
export function PostmanDialog({ onImported, onCancel }: { onImported: (made: ImportedItem) => Promise<void>; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const filesId = useId();
  const [files, setFiles] = useState("");
  const [read, setRead] = useState<PostmanItem | null>(null);
  const [choices, setChoices] = useState(FIRST_CHOICES);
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

  const readAs = async (as: OpenapiChoicesItem) => {
    const asked = wanted.current;
    const result = await commands.readPostman([...paths], as);
    if (asked !== wanted.current) {
      if (result.status === "ok") void commands.forgetPostman(result.data.turn);
      return null;
    }
    if (result.status === "error") return errorText(t, result.error);
    turn.current = result.data.turn;
    setRead(result.data);
    return null;
  };
  // One after another: the app keeps only what it read last.
  const last = useRef<Promise<unknown>>(Promise.resolve());
  const choose = (as: OpenapiChoicesItem) => {
    setChoices(as);
    setProblem(null);
    setReading((now) => now + 1);
    const asked = wanted.current;
    last.current = last.current.then(async () => {
      if (asked === wanted.current) setProblem(await readAs(as));
      setReading((now) => now - 1);
    });
  };

  if (read !== null) {
    return (
      <Preview
        read={read}
        choices={choices}
        reading={reading > 0}
        problem={problem}
        onChoose={choose}
        onImport={async (secrets) => {
          const result = await commands.importPostman(read.turn, secrets);
          if (result.status === "error") return errorText(t, result.error);
          await onImported(result.data);
          return null;
        }}
        onBack={() => {
          forget();
          setProblem(null);
          setRead(null);
        }}
        onCancel={onCancel}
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
        setChoices(FIRST_CHOICES);
        return readAs(FIRST_CHOICES);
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
  choices,
  reading,
  problem,
  onChoose,
  onImport,
  onBack,
  onCancel,
}: {
  read: PostmanItem;
  choices: OpenapiChoicesItem;
  /** It is being read again, as the last choice says. */
  reading: boolean;
  problem: string | null;
  onChoose: (choices: OpenapiChoicesItem) => void;
  onImport: (secrets: SecretsGoItem) => Promise<string | null>;
  onBack: () => void;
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
        <button type="button" className="button dialog-start" onClick={onBack}>
          {t("postman.back")}
        </button>
      }
      onConfirm={() => onImport(secrets)}
      onCancel={onCancel}
    >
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
        {problem !== null && (
          <p className="field-error" role="alert">
            {problem}
          </p>
        )}
      </section>
      {read.openapi !== null && <OpenapiChoices files={read.openapi.files} choices={choices} reading={reading} onChoose={onChoose} />}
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
