import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { whenText } from "../amounts";
import { type CommandError_Serialize as CommandError, commands, type CookieItem, type CookieWrittenItem, type KeptItem_Serialize as KeptItem } from "../bindings";
import { cookieForm, cookiesWith, NEW_COOKIE } from "../cookieForm";
import { errorText, keptProblemText } from "../errorText";
import { ConfirmDialog } from "./ConfirmDialog";
import { CookieDialog } from "./CookieDialog";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** The cookies that go with what is sent in an environment, or in none. A value may be a session:
 *  it is not here until the person asks for it. */
export function CookiesDialog({ environment, name, onClose }: { environment: string | null; name: string | null; onClose: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const [cookies, setCookies] = useState<readonly CookieItem[] | null>(null);
  const [values, setValues] = useState<ReadonlyMap<number, string>>(new Map());
  const [error, setError] = useState<CommandError | null>(null);
  const [kept, setKept] = useState<KeptItem | null>(null);
  /** The environment asks before they are kept. */
  const [isAsked, setIsAsked] = useState(false);
  const keepId = useId();

  const read = useCallback(async () => {
    const result = await commands.listCookies(environment);
    if (result.status === "ok") setCookies(result.data);
    else setError(result.error);
    if (environment === null) return;
    const now = await commands.cookiesKept(environment);
    if (now.status === "ok") setKept(now.data);
    else setError(now.error);
  }, [environment]);
  useEffect(() => void read(), [read]);
  const [filter, setFilter] = useState("");
  /** The one that is being written: `id` is the one that it changes. */
  const [writing, setWriting] = useState<{ readonly id: number | null; readonly first: CookieWrittenItem } | null>(null);

  const show = async (id: number) => {
    const result = await commands.readCookie(environment, id);
    if (result.status === "error") return setError(result.error);
    const { data } = result;
    // Another answer may have taken its place.
    if (data === null) await read();
    else setValues((now) => new Map(now).set(id, data));
  };
  const edit = async (cookie: CookieItem) => {
    const result = await commands.readCookie(environment, cookie.id);
    if (result.status === "error") return setError(result.error);
    if (result.data === null) await read();
    else setWriting({ id: cookie.id, first: cookieForm(cookie, result.data) });
  };
  const save = async (cookie: CookieWrittenItem) => {
    const result = await commands.writeCookie(environment, writing?.id ?? null, cookie);
    if (result.status === "error") return errorText(t, result.error);
    setError(null);
    await read();
    setWriting(null);
    return null;
  };
  const change = async (deleting: ReturnType<typeof commands.clearCookies>) => {
    const result = await deleting;
    setError(result.status === "error" ? result.error : null);
    await read();
  };
  const keep = async (saidYes: boolean) => {
    if (environment === null) return;
    const result = await commands.keepCookies(environment, saidYes);
    setError(result.status === "error" ? result.error : null);
    setIsAsked(result.status === "ok" && result.data === "asks");
    await read();
  };
  const isEmpty = cookies !== null && cookies.length === 0;
  const listed = cookiesWith(cookies ?? [], filter);
  const areKept = kept?.on === true;
  if (isAsked) {
    return <ConfirmDialog title={t("cookies.keepTitle", { name })} text={t("cookies.keepText")} confirm={t("cookies.keepConfirm")} cancel={t("dialog.cancel")} onConfirm={() => void keep(true)} onCancel={() => setIsAsked(false)} />;
  }
  if (writing !== null) {
    return <CookieDialog first={writing.first} isNew={writing.id === null} areKept={areKept} onSave={save} onCancel={() => setWriting(null)} />;
  }
  return (
    <Dialog title={name === null ? t("cookies.titleOfNone") : t("cookies.title", { name })} description={t(name === null ? "cookies.helpOfNone" : areKept ? "cookies.helpKept" : "cookies.help")} size="lg" onCancel={onClose}>
      {error !== null && (
        <p className="field-error" role="alert">
          {errorText(t, error)}
        </p>
      )}
      {environment !== null && kept !== null && (
        <div className="field">
          <div className="check-field">
            <input
              id={keepId}
              type="checkbox"
              className="checkbox"
              checked={kept.on}
              aria-describedby={`${keepId}-help`}
              onChange={(event) => void (event.target.checked ? keep(false) : change(commands.keepCookiesNoMore(environment)))}
            />
            <label htmlFor={keepId}>{t("cookies.keep")}</label>
          </div>
          <p id={`${keepId}-help`} className="field-help">
            {t("cookies.keepHelp")}
          </p>
          {kept.problem !== null && (
            <p className="field-error" role="alert">
              {keptProblemText(t, kept.problem)}
            </p>
          )}
        </div>
      )}
      {isEmpty && <p className="dialog-text">{t("cookies.empty")}</p>}
      {cookies !== null && !isEmpty && (
        <div className="field">
          <input type="text" className="input" aria-label={t("cookies.filter")} placeholder={t("cookies.filter")} spellCheck={false} autoComplete="off" value={filter} onChange={(event) => setFilter(event.target.value)} />
          <p className="field-help" role="status">
            {filter.trim() !== "" && (listed.length === 0 ? t("cookies.noneFound") : t("cookies.found", { count: listed.length, total: cookies.length }))}
          </p>
        </div>
      )}
      {listed.length > 0 && (
        <table className="rows rows-framed">
          <caption className="visually-hidden">{t("cookies.caption")}</caption>
          <thead>
            <tr>
              <th scope="col" className="rows-name-part">
                {t("rows.name")}
              </th>
              <th scope="col">{t("rows.value")}</th>
              <th scope="col" className="rows-place">
                {t("cookies.goesTo")}
              </th>
              <th scope="col" className="rows-type">
                {t("cookies.until")}
              </th>
              <th scope="col" className="rows-tool">
                <span className="visually-hidden">{t("cookies.edit")}</span>
              </th>
              <th scope="col" className="rows-tool">
                <span className="visually-hidden">{t("rows.remove")}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {listed.map((cookie) => (
              <tr key={cookie.id}>
                <th scope="row" className="rows-fixed">
                  {cookie.name}
                </th>
                <td className="rows-fixed">
                  {values.get(cookie.id) ?? (
                    <button type="button" className="button" aria-label={t("cookies.showOf", { name: cookie.name })} onClick={() => void show(cookie.id)}>
                      {t("cookies.show")}
                    </button>
                  )}
                </td>
                <td className="rows-fixed">
                  {cookie.domain}
                  {cookie.path}
                  {cookie.andBelow && <p className="field-help">{t("cookies.andBelow")}</p>}
                  {cookie.secure && <p className="field-help">{t("cookies.secure")}</p>}
                  {cookie.httpOnly && <p className="field-help">{t("cookies.httpOnly")}</p>}
                </td>
                <td className="rows-fixed">{cookie.expires == null ? t(areKept ? "cookies.untilUnused" : "cookies.untilClosed") : whenText(cookie.expires, i18n.language)}</td>
                <td className="rows-tool">
                  <button type="button" className="icon-button" aria-label={t("cookies.editOf", { name: cookie.name })} title={t("cookies.edit")} onClick={() => void edit(cookie)}>
                    <Icon name="edit" />
                  </button>
                </td>
                <td className="rows-tool">
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("cookies.deleteOf", { name: cookie.name })}
                    title={t("cookies.delete")}
                    onClick={(event) => {
                      // The focus goes to the row that takes its place, or stays in the dialog.
                      const row = event.currentTarget.closest("tr");
                      const next = row?.nextElementSibling ?? row?.previousElementSibling;
                      const all = event.currentTarget.closest("dialog");
                      (next?.querySelector<HTMLElement>(".rows-tool:last-child > button") ?? all?.querySelector<HTMLElement>("[data-autofocus]"))?.focus();
                      void change(commands.deleteCookie(environment, cookie.id));
                    }}
                  >
                    <Icon name="remove" />
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <div className="dialog-actions">
        <button type="button" className="button dialog-start" onClick={() => setWriting({ id: null, first: NEW_COOKIE })}>
          {t("cookies.add")}
        </button>
        {/* Not while some are out of sight: it deletes those too. */}
        {cookies !== null && !isEmpty && filter.trim() === "" && (
          <button
            type="button"
            className="button"
            onClick={(event) => {
              event.currentTarget.parentElement?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
              void change(commands.clearCookies(environment));
            }}
          >
            {t("cookies.deleteAll")}
          </button>
        )}
        <button type="button" className="button button-primary" data-autofocus onClick={onClose}>
          {t("dialog.close")}
        </button>
      </div>
    </Dialog>
  );
}
