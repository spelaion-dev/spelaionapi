import { type ReactNode, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError_Serialize as CommandError, commands, type KnownServerItem, type KnownServersItem } from "../bindings";
import { errorText } from "../errorText";
import { pageOf } from "../knownServers";
import { ConfirmDialog } from "./ConfirmDialog";
import { Icon } from "./Icons";

/** What the page has that is not lost while its question is asked in the place of Settings. */
export type ServersView = {
  readonly query: string;
  readonly removing: KnownServerItem | null;
  /** What became of the last one that was to be taken out. */
  readonly said: { readonly text: string; readonly trouble: boolean } | null;
};
export const SERVERS_VIEW: ServersView = { query: "", removing: null, said: null };

/** Settings' SSH servers: the keys that the person accepted, each with a button to take it out, and
 *  what is wrong with the ones that are not used. The person's own file is only shown. The core
 *  changes the app's, and nothing connects. */
export function KnownServersPage({ view: { query, said }, onView }: { view: ServersView; onView: (change: Partial<ServersView>) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [servers, setServers] = useState<KnownServersItem | null>(null);
  const [failure, setFailure] = useState<CommandError | null>(null);
  useEffect(() => {
    let gone = false;
    void commands.knownServers().then((result) => {
      if (gone) return;
      if (result.status === "ok") setServers(result.data);
      else setFailure(result.error);
    });
    return () => {
      gone = true;
    };
  }, []);

  const trouble = failure !== null ? errorText(t, failure) : said?.trouble === true ? said.text : null;
  const alert = trouble !== null && (
    <p className="settings-banner" role="alert">
      <Icon name="error" />
      <span>{trouble}</span>
    </p>
  );
  if (servers === null) return alert;
  const page = pageOf(servers, query);
  const nameOf = ({ hosts }: KnownServerItem) => hosts ?? t("knownServers.hashed");

  const row = (server: KnownServerItem, file: string, canGo: boolean) => (
    <li key={`${file}:${server.line}`} className="server-item">
      <div className="server-text">
        <span className="server-hosts">{nameOf(server)}</span>
        <span className="server-key">{[server.algorithm, server.fingerprint].filter((part) => part !== null).join(" ")}</span>
        {server.problem !== null && (
          <span className="field-error">
            <Icon name="error" />
            <span>{t(`knownServers.problems.${server.problem}`)}</span>
          </span>
        )}
        <span className="field-help">{t("knownServers.line", { line: server.line })}</span>
      </div>
      {canGo && server.problem !== "notText" && (
        <button type="button" className="button" aria-label={t("knownServers.removeOf", { hosts: nameOf(server), line: server.line })} onClick={() => onView({ removing: server, said: null })}>
          {t("knownServers.remove")}
        </button>
      )}
    </li>
  );
  const group = (which: "accepted" | "authorities" | "revoked" | "persons", help: string, rows: readonly ReactNode[], problem: string | null = null) => (
    <section className="server-group" aria-labelledby={`${id}-${which}`}>
      <h4 id={`${id}-${which}`} className="field-label">
        {t(`knownServers.${which}`)}
      </h4>
      <p className="field-help">{help}</p>
      {problem !== null && (
        <p className="field-error">
          <Icon name="error" />
          <span>{t("knownServers.notRead", { detail: problem })}</span>
        </p>
      )}
      {rows.length > 0 ? <ul className="server-list">{rows}</ul> : problem === null && <p className="field-help">{t(query.trim() === "" ? "knownServers.none" : "knownServers.noMatch")}</p>}
    </section>
  );
  const { app, persons } = servers;
  // Rare, and nothing to be done with them here: they are shown when there are some.
  const hasAny = (kind: KnownServerItem["kind"]) => [...app.lines, ...(persons?.lines ?? [])].some((server) => server.kind === kind);
  return (
    <>
      <p className="settings-intro">{t("knownServers.intro")}</p>
      {alert}
      <p className="field-help" role="status">
        {said?.trouble === false ? said.text : ""}
      </p>
      <div className="server-groups">
        <div className="tree-filter field-filter">
          <Icon name="search" />
          <input
            type="search"
            className="tree-filter-field"
            aria-label={t("knownServers.search")}
            placeholder={t("knownServers.search")}
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(event) => onView({ query: event.target.value })}
          />
        </div>
        {group(
          "accepted",
          t("knownServers.acceptedHelp", { file: app.file }),
          page.accepted.map((server) => row(server, app.file, true)),
          app.problem,
        )}
        {app.lines.some(({ kind }) => kind === "certAuthority") &&
          group(
            "authorities",
            t("knownServers.authoritiesHelp"),
            page.authorities.map((server) => row(server, app.file, true)),
          )}
        {hasAny("revoked") &&
          group(
            "revoked",
            t("knownServers.revokedHelp"),
            page.revoked.map(({ file, server }) => row(server, file, false)),
          )}
        {persons &&
          group(
            "persons",
            t("knownServers.personsHelp", { file: persons.file }),
            page.persons.map((server) => row(server, persons.file, false)),
            persons.problem,
          )}
      </div>
    </>
  );
}

/** Asks before one is taken out, with its line. */
export function RemoveServerDialog({ server, onDone }: { server: KnownServerItem; onDone: (said: ServersView["said"]) => void }) {
  const { t } = useTranslation("shell");
  const hosts = server.hosts ?? t("knownServers.hashed");
  const remove = async () => {
    const result = await commands.forgetKnownServer(server.line, server.text);
    if (result.status === "ok") onDone({ text: t("knownServers.removed", { hosts }), trouble: false });
    else onDone({ text: t("knownServers.notRemoved", { hosts, detail: errorText(t, result.error) }), trouble: true });
  };
  return (
    <ConfirmDialog
      title={t("knownServers.removeTitle")}
      text={t(server.kind === "certAuthority" ? "knownServers.removeAuthorityText" : "knownServers.removeText", { hosts })}
      exact={server.text}
      confirm={t("knownServers.removeConfirm")}
      cancel={t("dialog.cancel")}
      onConfirm={() => void remove()}
      onCancel={() => onDone(null)}
    />
  );
}
