import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type ImportedItem, type PostmanItem_Serialize as PostmanItem, type SecretsGoItem } from "../bindings";
import { errorText, reasonText } from "../errorText";
import { groupsOf, linesOf } from "../postman";
import { FormDialog } from "./RequestDialogs";
import { Segmented } from "./Segmented";

/** Brings collections and environments of other programs: first which files, and then what they have
 *  and what does not arrive, before anything is written. */
export function PostmanDialog({ onImported, onCancel }: { onImported: (made: ImportedItem) => Promise<void>; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const filesId = useId();
  const [files, setFiles] = useState("");
  const [read, setRead] = useState<PostmanItem | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const paths = linesOf(files);

  // The app has its secrets until then.
  const turn = useRef<number | null>(null);
  const forget = () => {
    if (turn.current !== null) void commands.forgetPostman(turn.current);
    turn.current = null;
  };
  useEffect(() => forget, []);

  if (read !== null) {
    return (
      <Preview
        read={read}
        onImport={async (secrets) => {
          const result = await commands.importPostman(read.turn, secrets);
          if (result.status === "error") return errorText(t, result.error);
          await onImported(result.data);
          return null;
        }}
        onBack={() => {
          forget();
          setRead(null);
        }}
        onCancel={onCancel}
      />
    );
  }
  const choose = async () => {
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
        <button type="button" className="button dialog-start" onClick={() => void choose()}>
          {t("postman.choose")}
        </button>
      }
      onConfirm={async () => {
        setProblem(null);
        const result = await commands.readPostman([...paths]);
        if (result.status === "error") return errorText(t, result.error);
        turn.current = result.data.turn;
        setRead(result.data);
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
  onImport,
  onBack,
  onCancel,
}: {
  read: PostmanItem;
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
      ready={!isEmpty}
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
      </section>
      {hasSecrets && (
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
