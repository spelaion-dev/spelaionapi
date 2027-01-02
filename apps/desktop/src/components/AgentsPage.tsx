import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError_Serialize as CommandError, commands, type McpClientItem, type McpSetupItem, type SetupItem } from "../bindings";
import { clientFileProblemText, errorText } from "../errorText";
import { type AccessView, AgentsAccess } from "./AgentsAccess";
import { Icon } from "./Icons";

/** Settings' MCP agents: what they may use (`AgentsAccess`), and making the program that runs an agent start `spelaionapi mcp`, showing first
 *  what is written and where. The core writes it, and only when its button is pressed. */
export function AgentsPage({ access, onAccess, onShowCalls }: { access: AccessView; onAccess: (change: Partial<AccessView>) => void; onShowCalls: () => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [setup, setSetup] = useState<McpSetupItem | null>(null);
  const [client, setClient] = useState<McpClientItem>("claudeCode");
  const [failure, setFailure] = useState<string | null>(null);
  const [isWriting, setWriting] = useState(false);
  /** What the last copy did, until another program is chosen. */
  const [copied, setCopied] = useState("");
  const read = useCallback(async (): Promise<CommandError | null> => {
    const result = await commands.mcpSetup();
    if (result.status === "error") return result.error;
    setSetup(result.data);
    return null;
  }, []);
  useEffect(() => {
    let gone = false;
    void read().then((error) => {
      if (!gone && error !== null) setFailure(errorText(t, error));
    });
    return () => {
      gone = true;
    };
  }, [read, t]);

  const chosen = setup?.clients.find((one) => one.client === client);
  const name = t(`agents.clients.${client}`);
  const add = async () => {
    // A second press while it is written.
    if (isWriting) return;
    setWriting(true);
    const result = await commands.setUpClient(client);
    const error = await read();
    setWriting(false);
    if (result.status === "error") setFailure(t("errors.clientNotSetUp", { client: name, detail: errorText(t, result.error) }));
    else setFailure(error === null ? null : errorText(t, error));
  };
  const copy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(t("agents.copied"));
    } catch (error) {
      setCopied(t("agents.notCopied", { detail: String(error) }));
    }
  };
  const state = (now: SetupItem): string => {
    switch (now.kind) {
      case "notThere":
      case "ready":
      case "turnedOff":
      case "noClient":
      case "different":
        return t(`agents.setup.${now.kind}`, { client: name });
      case "unusable":
        return t("agents.setup.unusable", { detail: clientFileProblemText(t, now.problem) });
      default: {
        const unknown: never = now;
        return unknown;
      }
    }
  };
  const alert = failure !== null && (
    <p className="settings-banner" role="alert">
      <Icon name="error" />
      <span>{failure}</span>
    </p>
  );
  if (setup === null || chosen === undefined) return alert;
  const isReady = chosen.setup.kind === "ready";
  return (
    <>
      <p className="settings-intro">{t("agents.intro")}</p>
      {alert}
      <div className="form">
        <AgentsAccess file={setup.accessFile} view={access} onView={onAccess} />
        <div className="field settings-field">
          <label htmlFor={`${id}-client`}>{t("agents.program")}</label>
          <select
            id={`${id}-client`}
            className="input"
            value={client}
            aria-describedby={setup.hasProgram ? `${id}-state` : undefined}
            onChange={(event) => {
              const next = setup.clients.find((one) => one.client === event.target.value);
              if (next === undefined) return;
              setClient(next.client);
              setFailure(null);
              setCopied("");
            }}
          >
            {setup.clients.map((one) => (
              <option key={one.client} value={one.client}>
                {t(`agents.clients.${one.client}`)}
              </option>
            ))}
          </select>
        </div>
        {setup.hasProgram ? (
          <p id={`${id}-state`} role="status" className="agents-state" data-state={chosen.setup.kind}>
            {isReady && <Icon name="chosen" />}
            <span>{state(chosen.setup)}</span>
          </p>
        ) : (
          <p className="agents-state">{t("agents.noProgram")}</p>
        )}
        <div className="field">
          <span className="field-label">{t("agents.file")}</span>
          <code className="agents-file">{chosen.file}</code>
        </div>
        <div className="agents-actions">
          {setup.hasProgram && (chosen.setup.kind === "notThere" || chosen.setup.kind === "different") && (
            <button type="button" className="button button-primary" aria-disabled={isWriting} onClick={() => void add()}>
              {t(chosen.setup.kind === "different" ? "agents.replace" : "agents.add", { client: name })}
            </button>
          )}
          <button type="button" className="button" onClick={() => void copy(chosen.byHand)}>
            {t("agents.copy")}
          </button>
          <span role="status" className="field-help">
            {copied}
          </span>
        </div>
        <div className="field">
          <label htmlFor={`${id}-text`}>{t("agents.byHand")}</label>
          <textarea id={`${id}-text`} className="input input-code" rows={Math.min(chosen.byHand.split("\n").length, 12)} readOnly spellCheck={false} value={chosen.byHand} />
          <p className="field-help">{t("agents.onlyOurs")}</p>
        </div>
        <div className="agents-actions">
          <button type="button" className="button" onClick={onShowCalls}>
            {t("agents.showCalls")}
          </button>
          <span className="field-help">{t("agents.calls")}</span>
        </div>
      </div>
    </>
  );
}
