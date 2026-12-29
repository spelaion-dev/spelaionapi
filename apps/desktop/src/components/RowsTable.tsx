import { useTranslation } from "react-i18next";
import type { Row } from "../address";
import { BLANK_PART, type PartRow } from "../drafts";
import { CONTENT_TYPES, HEADER_NAMES, valuesOf } from "../headers";
import { FileField } from "./FileField";
import { Icon } from "./Icons";
import { VariableField } from "./VariableField";

/** What each row of a table is. */
type RowKind = "parameter" | "header" | "field" | "part";

function EnabledCell({ kind, row, enabled, onChange }: { kind: RowKind; row: number; enabled: boolean | null; onChange: (enabled: boolean) => void }) {
  const { t } = useTranslation("shell");
  return (
    <td className="rows-tool">
      {enabled !== null && <input type="checkbox" aria-label={t(`rows.${kind}.enabledOf`, { row })} checked={enabled} onChange={(event) => onChange(event.target.checked)} />}
    </td>
  );
}

/** The name of a row, which no variable can be in. */
function NameCell({ label, value, suggestions, onChange }: { label: string; value: string; suggestions?: readonly string[]; onChange: (value: string) => void }) {
  return (
    <td>
      {suggestions === undefined ? (
        <input type="text" className={NAME_FIELD} aria-label={label} spellCheck={false} autoComplete="off" value={value} onChange={(event) => onChange(event.target.value)} />
      ) : (
        <VariableField className={NAME_FIELD} aria-label={label} value={value} takesVariables={false} suggestions={suggestions} onChange={onChange} />
      )}
    </td>
  );
}

const NAME_FIELD = "rows-field rows-field-name";

function ValueCell({ label, called, value, suggestions, onChange }: { label: string; called: string; value: string; suggestions?: readonly string[]; onChange: (value: string) => void }) {
  return (
    <td>
      <VariableField className="rows-field" aria-label={label} called={called} value={value} suggestions={suggestions ?? []} onChange={onChange} />
    </td>
  );
}

function RemoveCell({ kind, row, isBlank, onRemove }: { kind: RowKind; row: number; isBlank: boolean; onRemove: () => void }) {
  const { t } = useTranslation("shell");
  return (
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
            onRemove();
          }}
        >
          <Icon name="remove" />
        </button>
      )}
    </td>
  );
}

/** The heading of a column that has only a control. */
function ToolHeading({ children }: { children: string }) {
  return (
    <th scope="col" className="rows-tool">
      <span className="visually-hidden">{children}</span>
    </th>
  );
}

/** Rows of a name and a value that can be turned off: a request's parameters, its headers or the
 *  fields of its form. The last one is always blank, and becomes a row when something is written
 *  in it. */
export function RowsTable({
  kind,
  rows,
  nextRow,
  onChange,
  onRemove,
}: {
  kind: Exclude<RowKind, "part">;
  rows: readonly Row[];
  /** The id of the row that the blank one becomes. */
  nextRow: number;
  onChange: (id: number, change: Partial<Omit<Row, "id">>) => void;
  onRemove: (id: number) => void;
}) {
  const { t } = useTranslation("shell");
  const isHeader = kind === "header";
  const blank: Row = { id: nextRow, name: "", value: "", enabled: true, description: null };
  return (
    <table className="rows">
      <caption className={kind === "parameter" ? "rows-caption" : "visually-hidden"}>{t(`rows.${kind}.caption`)}</caption>
      <thead>
        <tr>
          <ToolHeading>{t("rows.enabled")}</ToolHeading>
          <th scope="col" className="rows-name">
            {t("rows.name")}
          </th>
          <th scope="col">{t("rows.value")}</th>
          <ToolHeading>{t("rows.remove")}</ToolHeading>
        </tr>
      </thead>
      <tbody>
        {[...rows, blank].map(({ id, name, value, enabled, description }, at) => {
          const row = at + 1;
          const isBlank = at === rows.length;
          return (
            <tr key={id} data-enabled={enabled} title={description ?? undefined}>
              <EnabledCell kind={kind} row={row} enabled={isBlank ? null : enabled} onChange={(enabled) => onChange(id, { enabled })} />
              <NameCell label={t(`rows.${kind}.nameOf`, { row })} value={name} {...(isHeader ? { suggestions: HEADER_NAMES } : {})} onChange={(name) => onChange(id, { name })} />
              <ValueCell label={t(`rows.${kind}.valueOf`, { row })} called={name} value={value} {...(isHeader ? { suggestions: valuesOf(name) } : {})} onChange={(value) => onChange(id, { value })} />
              <RemoveCell kind={kind} row={row} isBlank={isBlank} onRemove={() => onRemove(id)} />
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** The parts of a body: each one a value or a file, and what it says it is. */
export function PartsTable({
  parts,
  nextRow,
  onChange,
  onRemove,
  onChoose,
}: {
  parts: readonly PartRow[];
  nextRow: number;
  onChange: (id: number, change: Partial<Omit<PartRow, "id">>) => void;
  onRemove: (id: number) => void;
  /** Asks for the file of a part. */
  onChoose: (id: number) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <table className="rows">
      <caption className="visually-hidden">{t("rows.part.caption")}</caption>
      <thead>
        <tr>
          <ToolHeading>{t("rows.enabled")}</ToolHeading>
          <th scope="col" className="rows-name-part">
            {t("rows.name")}
          </th>
          <th scope="col" className="rows-kind">
            {t("rows.part.kind")}
          </th>
          <th scope="col">{t("rows.value")}</th>
          <th scope="col" className="rows-type">
            {t("rows.part.type")}
          </th>
          <ToolHeading>{t("rows.remove")}</ToolHeading>
        </tr>
      </thead>
      <tbody>
        {[...parts, { ...BLANK_PART, id: nextRow }].map(({ id, name, value, enabled, description, isFile, file, contentType }, at) => {
          const row = at + 1;
          const isBlank = at === parts.length;
          return (
            <tr key={id} data-enabled={enabled} title={description ?? undefined}>
              <EnabledCell kind="part" row={row} enabled={isBlank ? null : enabled} onChange={(enabled) => onChange(id, { enabled })} />
              <NameCell label={t("rows.part.nameOf", { row })} value={name} onChange={(name) => onChange(id, { name })} />
              <td>
                <select className="rows-field" aria-label={t("rows.part.kindOf", { row })} value={isFile ? "file" : "value"} onChange={(event) => onChange(id, { isFile: event.target.value === "file" })}>
                  <option value="value">{t("rows.part.isValue")}</option>
                  <option value="file">{t("rows.part.isFile")}</option>
                </select>
              </td>
              {isFile ? (
                <td>
                  <FileField label={t("rows.part.fileOf", { row })} choose={t("rows.part.chooseOf", { row })} inTable takesVariables value={file} onChange={(file) => onChange(id, { file })} onChoose={() => onChoose(id)} />
                </td>
              ) : (
                <ValueCell label={t("rows.part.valueOf", { row })} called={name} value={value} onChange={(value) => onChange(id, { value })} />
              )}
              <ValueCell label={t("rows.part.typeOf", { row })} called="content_type" value={contentType} suggestions={CONTENT_TYPES} onChange={(contentType) => onChange(id, { contentType })} />
              <RemoveCell kind="part" row={row} isBlank={isBlank} onRemove={() => onRemove(id)} />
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
              <VariableField className="rows-field" aria-label={t("rows.path.valueOf", { name })} called={name} value={values[name] ?? ""} onChange={(value) => onChange(name, value)} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
