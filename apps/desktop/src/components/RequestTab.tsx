import { Channel } from "@tauri-apps/api/core";
import { type FormEvent, memo, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type SendStateItem } from "../bindings";
import { type Draft, METHODS, type Written } from "../drafts";
import { errorText } from "../errorText";
import { NOTHING, type SendCommands, type SendView, TabSends, underWay } from "../sends";
import { AnswerPanel } from "./AnswerPanel";
import { CodeEditor, type EditorPreferences } from "./CodeEditor";

const CORE: SendCommands = {
  send: async (draft, told) => {
    const states = new Channel<SendStateItem>();
    states.onmessage = told;
    const result = await commands.sendRequest(draft, states);
    return result.status === "ok" ? { send: result.data } : { error: result.error };
  },
  cancel: (send) => void commands.cancelSend(send),
  forget: (send) => void commands.forgetSend(send),
};

/** An open request: its method and address, its body, written as JSON, and what it got. It stays
 *  in the page while another tab is in front, so its editor keeps its cursor and its undo. */
export const RequestTab = memo(function RequestTab({
  draft,
  active,
  preferences,
  onWrite,
}: {
  draft: Draft;
  active: boolean;
  preferences: EditorPreferences;
  onWrite: (id: number, change: Partial<Written>) => void;
}) {
  const { t } = useTranslation("shell");
  const [view, setView] = useState<SendView>(NOTHING);
  const sends = useRef<TabSends | null>(null);
  sends.current ??= new TabSends(CORE, setView);
  // Its answer goes with the tab.
  useEffect(() => () => sends.current?.forget(), []);

  const { id, method, address, body } = draft;
  const onSend = (event: FormEvent) => {
    event.preventDefault();
    void sends.current?.send({ method, address: address.trim(), body });
  };

  return (
    <section id={`tab-panel-${id}`} className="tab-panel" role="tabpanel" aria-labelledby={`tab-${id}`} hidden={!active}>
      <form className="request-line" onSubmit={onSend}>
        <select className="input request-method" aria-label={t("request.method")} value={method} onChange={(event) => onWrite(id, { method: event.target.value })}>
          {METHODS.map((one) => (
            <option key={one} value={one}>
              {one}
            </option>
          ))}
        </select>
        <input
          type="text"
          inputMode="url"
          className="input request-address"
          aria-label={t("request.address")}
          aria-invalid={view.kind === "refused"}
          aria-describedby={view.kind === "refused" ? `refused-${id}` : undefined}
          placeholder={t("request.addressExample")}
          spellCheck={false}
          autoComplete="off"
          value={address}
          onChange={(event) => onWrite(id, { address: event.target.value })}
        />
        <button type="submit" className="button button-primary" disabled={underWay(view)}>
          {t("request.send")}
        </button>
      </form>
      {view.kind === "refused" && (
        <p id={`refused-${id}`} className="field-error request-refused" role="alert">
          {errorText(t, view.error)}
        </p>
      )}
      <h2 className="request-heading">{t("request.body")}</h2>
      <CodeEditor label={t("request.bodyEditor")} initial={body} preferences={preferences} onChange={(text) => onWrite(id, { body: text })} />
      {view.kind === "sent" && <AnswerPanel send={view.send} state={view.state} fontSize={preferences.fontSize} onCancel={() => sends.current?.cancel()} />}
    </section>
  );
});
