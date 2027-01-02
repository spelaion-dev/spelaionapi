import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { placesWith } from "../agentsAccess";
import { type CollectionForAgentsItem, commands, type EnvironmentForAgentsItem, type ForAgentsItem_Serialize as ForAgentsItem, type WrittenAccessItem_Serialize as WrittenAccessItem } from "../bindings";
import { errorText } from "../errorText";
import { ConfirmDialog } from "./ConfirmDialog";
import { Icon } from "./Icons";

type Asked = { readonly collection: CollectionForAgentsItem; readonly environment: EnvironmentForAgentsItem };

/** What the page has that is not lost while its question is asked in the place of Settings. */
export type AccessView = {
  readonly query: string;
  readonly asking: Asked | null;
  /** What became of the last change. */
  readonly said: { readonly text: string; readonly trouble: boolean } | null;
};
export const ACCESS_VIEW: AccessView = { query: "", asking: null, said: null };

/** What agents may use: each collection, with a box for each environment that it can be sent in. The
 *  core writes it, and refuses a guarded environment until the person was asked: then it asks. */
export function AgentsAccess({ file, view: { query, said }, onView }: { file: string; view: AccessView; onView: (change: Partial<AccessView>) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [all, setAll] = useState<ForAgentsItem | null>(null);
  /** It does not load: agents have nothing, and nothing is changed. */
  const [problem, setProblem] = useState<string | null>(null);
  const isChanging = useRef(false);
  const isGone = useRef(false);
  const read = useCallback(async () => {
    const result = await commands.agentsAccess();
    if (isGone.current) return;
    setAll(result.status === "ok" ? result.data : null);
    setProblem(result.status === "ok" ? null : errorText(t, result.error));
  }, [t]);
  useEffect(() => {
    isGone.current = false;
    void read();
    return () => {
      isGone.current = true;
    };
  }, [read]);

  const change = async (work: () => Promise<AccessView["said"] | "asks">) => {
    // One at a time: what is shown is what there was before.
    if (isChanging.current) return;
    isChanging.current = true;
    const came = await work();
    if (came !== "asks") {
      onView({ said: came });
      await read();
    }
    isChanging.current = false;
  };
  const give = (asked: Asked) =>
    change(async () => {
      const result = await commands.giveAgentsAccess(asked.collection.id, asked.environment.id, false);
      const names = namesOf(asked);
      if (result.status === "ok") return { text: t("agentsAccess.given", names), trouble: false };
      if (result.error.kind !== "guardedFromAgents") return { text: errorText(t, result.error), trouble: true };
      onView({ asking: asked, said: null });
      return "asks";
    });
  const take = (asked: Asked) =>
    change(async () => {
      const result = await commands.takeAgentsAccess(asked.collection.id, asked.environment.id);
      return result.status === "ok" ? { text: t("agentsAccess.taken", namesOf(asked)), trouble: false } : { text: errorText(t, result.error), trouble: true };
    });
  const forget = (written: WrittenAccessItem) =>
    change(async () => {
      const result = await commands.forgetAgentsAccess(written);
      return result.status === "ok" ? { text: t("agentsAccess.taken", written), trouble: false } : { text: errorText(t, result.error), trouble: true };
    });

  const trouble = problem ?? (said?.trouble === true ? said.text : null);
  const places = all === null ? [] : placesWith(all, query);
  const hasSome = all?.places.some(({ collections }) => collections.length > 0) === true;
  const box = (collection: CollectionForAgentsItem, environment: EnvironmentForAgentsItem, inTeam: boolean) => {
    const own = `${id}-${collection.id}-${environment.id}`;
    const isGiven = collection.given.includes(environment.id);
    const { agents } = environment;
    return (
      <div key={environment.id} className="check-field">
        <input
          id={own}
          type="checkbox"
          className="checkbox"
          checked={isGiven}
          // What is there can always be taken back.
          disabled={agents === "doesNotLoad" && !isGiven}
          aria-describedby={agents === "read" ? undefined : `${own}-why`}
          onChange={() => void (isGiven ? take : give)({ collection, environment })}
        />
        <div className="agents-environment">
          <label htmlFor={own}>{inTeam && environment.isPersons ? t("agentsAccess.yours", { name: environment.name }) : environment.name}</label>
          {agents !== "read" && (
            <span id={`${own}-why`} className="field-help">
              {t(`agentsAccess.nothingSent.${agents}`)}
            </span>
          )}
        </div>
      </div>
    );
  };
  return (
    <section className="agents-access" aria-labelledby={`${id}-title`}>
      <h4 id={`${id}-title`} className="field-label">
        {t("agentsAccess.title")}
      </h4>
      <p className="field-help">{t("agentsAccess.help")}</p>
      <code className="agents-file">{file}</code>
      {trouble !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{trouble}</span>
        </p>
      )}
      <p className="field-help" role="status">
        {said?.trouble === false ? said.text : ""}
      </p>
      {all !== null && !hasSome && <p className="field-help">{t("agentsAccess.noCollections")}</p>}
      {hasSome && (
        <div className="tree-filter field-filter">
          <Icon name="search" />
          <input
            type="search"
            className="tree-filter-field"
            aria-label={t("agentsAccess.search")}
            placeholder={t("agentsAccess.search")}
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(event) => onView({ query: event.target.value })}
          />
        </div>
      )}
      {hasSome && places.length === 0 && <p className="field-help">{t("agentsAccess.noMatch")}</p>}
      {places.map((place) => (
        <section key={place.id ?? ""} className="agents-place" aria-labelledby={`${id}-${place.id ?? ""}`}>
          <h5 id={`${id}-${place.id ?? ""}`} className="agents-place-name">
            {place.team === null ? t("agentsAccess.own") : t("agentsAccess.team", { name: place.team })}
          </h5>
          {place.environments.length === 0 && <p className="field-help">{t("agentsAccess.noEnvironments")}</p>}
          {place.environments.length > 0 &&
            place.collections.map((collection) => (
              <fieldset key={collection.id} className="agents-collection">
                <legend>{collection.name}</legend>
                {place.environments.map((environment) => box(collection, environment, place.team !== null))}
              </fieldset>
            ))}
        </section>
      ))}
      {all !== null && all.ofNothing.length > 0 && (
        <section className="agents-place" aria-labelledby={`${id}-nothing`}>
          <h5 id={`${id}-nothing`} className="agents-place-name">
            {t("agentsAccess.ofNothing")}
          </h5>
          <p className="field-help">{t("agentsAccess.ofNothingHelp")}</p>
          {all.ofNothing.map((written, at) => (
            <div key={at} className="agents-written">
              <div className="agents-environment">
                <span>{t("agentsAccess.written", { collection: written.collection, environment: written.environment })}</span>
                {written.folder !== null && <code className="agents-file">{written.folder}</code>}
              </div>
              <button type="button" className="button" aria-label={t("agentsAccess.removeOf", { collection: written.collection, environment: written.environment })} onClick={() => void forget(written)}>
                {t("agentsAccess.remove")}
              </button>
            </div>
          ))}
        </section>
      )}
    </section>
  );
}

function namesOf({ collection, environment }: Asked) {
  return { collection: collection.name, environment: environment.name };
}

/** Asks before agents have a guarded environment. */
export function GiveAccessDialog({ asked, onDone }: { asked: Asked; onDone: (said: AccessView["said"]) => void }) {
  const { t } = useTranslation("shell");
  const give = async () => {
    const result = await commands.giveAgentsAccess(asked.collection.id, asked.environment.id, true);
    onDone(result.status === "ok" ? { text: t("agentsAccess.given", namesOf(asked)), trouble: false } : { text: errorText(t, result.error), trouble: true });
  };
  return (
    <ConfirmDialog
      title={t("agentsAccess.askTitle", namesOf(asked))}
      text={t("agentsAccess.askText", namesOf(asked))}
      confirm={t("agentsAccess.askConfirm")}
      cancel={t("dialog.cancel")}
      onConfirm={() => void give()}
      onCancel={() => onDone(null)}
    />
  );
}
