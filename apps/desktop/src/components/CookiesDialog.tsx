import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { whenText } from "../amounts";
import { type CommandError_Serialize as CommandError, commands, type CookieItem } from "../bindings";
import { errorText } from "../errorText";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** The cookies that go with what is sent in an environment, or in none. A value may be a session:
 *  it is not here until the person asks for it. */
export function CookiesDialog({ environment, name, onClose }: { environment: string | null; name: string | null; onClose: () => void }) {
  const { t, i18n } = useTranslation("shell");
  const [cookies, setCookies] = useState<readonly CookieItem[] | null>(null);
  const [values, setValues] = useState<ReadonlyMap<number, string>>(new Map());
  const [error, setError] = useState<CommandError | null>(null);

  const read = useCallback(async () => {
    const result = await commands.listCookies(environment);
    if (result.status === "ok") setCookies(result.data);
    else setError(result.error);
  }, [environment]);
  useEffect(() => void read(), [read]);

  const show = async (id: number) => {
    const result = await commands.readCookie(environment, id);
    if (result.status === "error") return setError(result.error);
    const { data } = result;
    // Another answer may have taken its place.
    if (data === null) await read();
    else setValues((now) => new Map(now).set(id, data));
  };
  const change = async (deleting: ReturnType<typeof commands.clearCookies>) => {
    const result = await deleting;
    setError(result.status === "error" ? result.error : null);
    await read();
  };
  const isEmpty = cookies !== null && cookies.length === 0;
  return (
    <Dialog title={name === null ? t("cookies.titleOfNone") : t("cookies.title", { name })} description={t(name === null ? "cookies.helpOfNone" : "cookies.help")} size="lg" onCancel={onClose}>
      {error !== null && (
        <p className="field-error" role="alert">
          {errorText(t, error)}
        </p>
      )}
      {isEmpty && <p className="dialog-text">{t("cookies.empty")}</p>}
      {cookies !== null && !isEmpty && (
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
                <span className="visually-hidden">{t("rows.remove")}</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {cookies.map((cookie) => (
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
                <td className="rows-fixed">{cookie.expires == null ? t("cookies.untilClosed") : whenText(cookie.expires, i18n.language)}</td>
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
                      (next?.querySelector<HTMLElement>(".rows-tool > button") ?? all?.querySelector<HTMLElement>("[data-autofocus]"))?.focus();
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
        {cookies !== null && !isEmpty && (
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
