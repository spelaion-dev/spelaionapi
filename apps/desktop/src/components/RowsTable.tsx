import { useTranslation } from "react-i18next";
import type { Row } from "../address";
import { Icon } from "./Icons";

/** Rows of a name and a value that can be turned off: a request's parameters or its headers. The
 *  last one is always blank, and becomes a row when something is written in it. */
export function RowsTable({
  kind,
  rows,
  nextRow,
  onChange,
  onRemove,
}: {
  kind: "parameter" | "header";
  rows: readonly Row[];
  /** The id of the row that the blank one becomes. */
  nextRow: number;
  onChange: (id: number, change: Partial<Omit<Row, "id">>) => void;
  onRemove: (id: number) => void;
}) {
  const { t } = useTranslation("shell");
  const blank: Row = { id: nextRow, name: "", value: "", enabled: true, description: null };
  return (
    <table className="rows">
      <caption className={kind === "header" ? "visually-hidden" : "rows-caption"}>{t(`rows.${kind}.caption`)}</caption>
      <thead>
        <tr>
          <th scope="col" className="rows-tool">
            <span className="visually-hidden">{t("rows.enabled")}</span>
          </th>
          <th scope="col" className="rows-name">
            {t("rows.name")}
          </th>
          <th scope="col">{t("rows.value")}</th>
          <th scope="col" className="rows-tool">
            <span className="visually-hidden">{t("rows.remove")}</span>
          </th>
        </tr>
      </thead>
      <tbody>
        {[...rows, blank].map(({ id, name, value, enabled, description }, at) => {
          const row = at + 1;
          const isBlank = at === rows.length;
          return (
            <tr key={id} data-enabled={enabled} title={description ?? undefined}>
              <td className="rows-tool">
                {!isBlank && (
                  <input type="checkbox" aria-label={t(`rows.${kind}.enabledOf`, { row })} checked={enabled} onChange={(event) => onChange(id, { enabled: event.target.checked })} />
                )}
              </td>
              <td>
                <input
                  type="text"
                  className="rows-field rows-field-name"
                  aria-label={t(`rows.${kind}.nameOf`, { row })}
                  spellCheck={false}
                  autoComplete="off"
                  value={name}
                  onChange={(event) => onChange(id, { name: event.target.value })}
                />
              </td>
              <td>
                <input
                  type="text"
                  className="rows-field"
                  aria-label={t(`rows.${kind}.valueOf`, { row })}
                  spellCheck={false}
                  autoComplete="off"
                  value={value}
                  onChange={(event) => onChange(id, { value: event.target.value })}
                />
              </td>
              <td className="rows-tool">
                {!isBlank && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t(`rows.${kind}.removeOf`, { row })}
                    title={t("rows.remove")}
                    onClick={(event) => {
                      // The focus goes to the row that takes its place: there is always one.
                      event.currentTarget.closest("tr")?.nextElementSibling?.querySelector<HTMLElement>(".rows-field-name")?.focus();
                      onRemove(id);
                    }}
                  >
                    <Icon name="remove" />
                  </button>
                )}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** The values of an address's path: its names are the address's own. */
export function PathTable({ names, values, onChange }: { names: readonly string[]; values: Readonly<Record<string, string>>; onChange: (name: string, value: string) => void }) {
  const { t } = useTranslation("shell");
  return (
    <table className="rows">
      <caption className="rows-caption">{t("rows.path.caption")}</caption>
      <thead>
        <tr>
          <th scope="col" className="rows-name">
            {t("rows.name")}
          </th>
          <th scope="col">{t("rows.value")}</th>
        </tr>
      </thead>
      <tbody>
        {names.map((name) => (
          <tr key={name}>
            <th scope="row" className="rows-fixed">
              {name}
            </th>
            <td>
              <input
                type="text"
                className="rows-field"
                aria-label={t("rows.path.valueOf", { name })}
                spellCheck={false}
                autoComplete="off"
                value={values[name] ?? ""}
                onChange={(event) => onChange(name, event.target.value)}
              />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
