import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type ExportFormatItem, type ExportItem_Serialize as ExportItem, type OfferedEnvironmentItem } from "../bindings";
import { errorText, reasonText } from "../errorText";
import { groupsOf } from "../export";
import { FileField } from "./FileField";
import { FormDialog } from "./RequestDialogs";
import { Segmented } from "./Segmented";

const FORMATS: readonly ExportFormatItem[] = ["postman", "openApi", "http", "files"];

/** Writes the collection `id` in another format: first which one and with which environments, and
 *  then what goes, what does not and where, before anything is written. */
export function ExportDialog({ id, name, onDone, onCancel }: { id: string; name: string; onDone: () => void; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const helpId = useId();
  const [format, setFormat] = useState<ExportFormatItem>("postman");
  const [offered, setOffered] = useState<readonly OfferedEnvironmentItem[] | null>(null);
  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [problem, setProblem] = useState<string | null>(null);
  const [made, setMade] = useState<ExportItem | null>(null);

  const turn = useRef<number | null>(null);
  const forget = () => {
    if (turn.current !== null) void commands.forgetExport(turn.current);
    turn.current = null;
  };
  useEffect(() => forget, []);
  useEffect(() => {
    let isHere = true;
    void commands.environmentsToExport(id).then((result) => {
      if (!isHere) return;
      if (result.status === "error") {
        setProblem(errorText(t, result.error));
        return;
      }
      setOffered(result.data);
      setChosen(new Set(result.data.filter((one) => one.isSuggested).map((one) => one.id)));
    });
    return () => {
      isHere = false;
    };
  }, [id, t]);

  if (made !== null) {
    return (
      <Preview
        name={name}
        made={made}
        onDone={onDone}
        onBack={() => {
          forget();
          setMade(null);
        }}
        onCancel={onCancel}
      />
    );
  }
  const choose = (environment: string, goes: boolean) =>
    setChosen((now) => {
      const next = new Set(now);
      if (goes) next.add(environment);
      else next.delete(environment);
      return next;
    });
  return (
    <FormDialog
      key="format"
      title={t("export.title", { name })}
      description={t("export.text")}
      size="md"
      confirm={t("export.next")}
      ready={offered !== null}
      onConfirm={async () => {
        const result = await commands.makeExport(id, [...chosen], format);
        if (result.status === "error") return errorText(t, result.error);
        turn.current = result.data.turn;
        setMade(result.data);
        return null;
      }}
      onCancel={onCancel}
    >
      <section className="import-part">
        <h3 className="import-title">{t("export.format")}</h3>
        <Segmented label={t("export.format")} value={format} options={FORMATS.map((one) => [one, t(`export.formats.${one}`)] as const)} describedBy={helpId} onChange={setFormat} />
        <p id={helpId} className="field-help">
          {t(`export.help.${format}`)}
        </p>
      </section>
      {offered !== null && offered.length > 0 && (
        <section className="import-part" role="group" aria-labelledby={`${helpId}-environments`}>
          <h3 id={`${helpId}-environments`} className="import-title">
            {t("export.environments")}
          </h3>
          {offered.map((one, index) => (
            <div key={one.id} className="check-field">
              <input id={`${helpId}-${index}`} type="checkbox" className="checkbox" checked={chosen.has(one.id)} onChange={(event) => choose(one.id, event.target.checked)} />
              <label htmlFor={`${helpId}-${index}`}>{one.name}</label>
            </div>
          ))}
        </section>
      )}
      {problem !== null && (
        <p className="field-error" role="alert">
          {problem}
        </p>
      )}
    </FormDialog>
  );
}

function Preview({ name, made, onDone, onBack, onCancel }: { name: string; made: ExportItem; onDone: () => void; onBack: () => void; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const [folder, setFolder] = useState("");
  // The files that are in the folder already and that the person was told: only over those.
  const [over, setOver] = useState<readonly string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const groups = groupsOf(t, reasonText, made.leftOut);
  const writeIn = (path: string) => {
    setFolder(path);
    setOver([]);
    setProblem(null);
  };
  const choose = async () => {
    const result = await commands.chooseFolder();
    if (result.status === "error") setProblem(errorText(t, result.error));
    else if (result.data !== null) writeIn(result.data);
  };
  return (
    <FormDialog
      key="preview"
      title={t("export.title", { name })}
      description={t("export.previewText")}
      size="md"
      confirm={over.length > 0 ? t("export.replace") : t("export.confirm")}
      ready={folder.trim() !== ""}
      start={
        <button type="button" className="button dialog-start" onClick={onBack}>
          {t("export.back")}
        </button>
      }
      onConfirm={async () => {
        setProblem(null);
        const result = await commands.writeExport(made.turn, folder, [...over]);
        if (result.status === "ok") {
          onDone();
          return null;
        }
        const { error } = result;
        setOver(error.kind === "notExported" && error.problem.kind === "alreadyThere" ? error.problem.files : []);
        return errorText(t, error);
      }}
      onCancel={onCancel}
    >
      <section className="import-part">
        <h3 className="import-title">{t("export.goes")}</h3>
        <ul className="import-list">
          {made.files.map((file) => (
            <li key={file}>{file}</li>
          ))}
        </ul>
        <p className="field-help">{[t("postman.requests", { count: made.requests }), t("postman.folders", { count: made.folders })].join(" · ")}</p>
      </section>
      <section className="import-part">
        <h3 className="import-title">{t("export.secrets")}</h3>
        <p className="dialog-text">{made.secrets.length === 0 ? t("export.noSecrets") : t("export.secretsText", { names: made.secrets.join(", ") })}</p>
      </section>
      <section className="import-part">
        <h3 className="import-title">{t("export.leftOut")}</h3>
        {groups.length === 0 && <p className="dialog-text">{t("export.allGoes")}</p>}
        {groups.map(({ kind, items }) => (
          <details key={kind} className="import-group">
            <summary>{t("postman.counted", { what: t(`export.kinds.${kind}`), count: items.length })}</summary>
            <ul className="import-list">
              {items.map((text, index) => (
                <li key={index}>{text}</li>
              ))}
            </ul>
          </details>
        ))}
        {made.noValue.length > 0 && <p className="field-help">{t("export.noValue", { names: made.noValue.join(", ") })}</p>}
      </section>
      <div className="field">
        <span className="field-label">{t("export.folder")}</span>
        <FileField label={t("export.folder")} choose={t("export.choose")} button={t("folders.chooseFolder")} value={folder} onChange={writeIn} onChoose={() => void choose()} />
        {problem !== null && (
          <p className="field-error" role="alert">
            {problem}
          </p>
        )}
      </div>
    </FormDialog>
  );
}
