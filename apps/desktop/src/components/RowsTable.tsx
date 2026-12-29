import type { KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import type { Row } from "../address";
import { BLANK_CAPTURE, BLANK_PART, CAPTURE_FROM, type CaptureRow, hasPlace, type PartRow } from "../drafts";
import { CONTENT_TYPES, HEADER_NAMES, valuesOf } from "../headers";
import type { RowsKind } from "../rowsText";
import { useRowDrag } from "../useRowDrag";
import { FileField } from "./FileField";
import { Icon } from "./Icons";
import { VariableField } from "./VariableField";

function EnabledCell({ kind, row, enabled, onChange }: { kind: RowsKind; row: number; enabled: boolean | null; onChange: (enabled: boolean) => void }) {
  const { t } = useTranslation("shell");
  return (
    <td className="rows-tool">
      {enabled !== null && <input type="checkbox" aria-label={t(`rows.${kind}.enabledOf`, { row })} checked={enabled} onChange={(event) => onChange(event.target.checked)} />}
    </td>
  );
}

/** What a field of one line shows of a text that has more: only that. Writing in it would join the
 *  lines, so it is changed where they are seen, as text. */
function LinesField({ className = "rows-field", label, value }: { className?: string; label: string; value: string }) {
  const { t } = useTranslation("shell");
  return <input type="text" className={className} aria-label={label} title={t("rows.manyLines")} readOnly value={value.replace(/\s*[\r\n]\s*/g, " ")} />;
}

const hasLines = (text: string) => /[\r\n]/.test(text);

/** Moves a row: it is dragged, or the arrows take it up and down. */
function MoveCell({ kind, row, isBlank, onPress, onMove }: { kind: RowsKind; row: number; isBlank: boolean; onPress: (y: number) => void; onMove: (step: 1 | -1) => void }) {
  const { t } = useTranslation("shell");
  const onKey = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    event.preventDefault();
    onMove(event.key === "ArrowDown" ? 1 : -1);
    // It is the same button in its new place, which can be out of sight.
    const button = event.currentTarget;
    requestAnimationFrame(() => {
      button.focus();
      button.scrollIntoView({ block: "nearest" });
    });
  };
  return (
    <td className="rows-tool rows-move">
      {!isBlank && (
        <button
          type="button"
          className="icon-button rows-grip"
          aria-label={t(`rows.${kind}.moveOf`, { row })}
          title={t("rows.moveHow")}
          onKeyDown={onKey}
          onPointerDown={(event) => {
            if (event.button === 0) onPress(event.clientY);
          }}
        >
          <Icon name="move" />
        </button>
      )}
    </td>
  );
}

/** What a row is for, which is only for people: no variable is in it. */
function DescriptionCell({ kind, row, isBlank, description, onChange }: { kind: RowsKind; row: number; isBlank: boolean; description: string | null; onChange: (description: string | null) => void }) {
  const { t } = useTranslation("shell");
  const label = t(`rows.${kind}.descriptionOf`, { row });
  const text = description ?? "";
  if (isBlank) return <td />;
  return (
    <td>
      {hasLines(text) ? (
        <LinesField label={label} value={text} />
      ) : (
        <input type="text" className="rows-field rows-description" aria-label={label} title={text === "" ? undefined : text} value={text} onChange={(event) => onChange(event.target.value === "" ? null : event.target.value)} />
      )}
    </td>
  );
}

/** The name of a row, which no variable can be in. */
function NameCell({ label, value, suggestions, onChange }: { label: string; value: string; suggestions?: readonly string[]; onChange: (value: string) => void }) {
  return (
    <td>
      {hasLines(value) ? (
        <LinesField className={NAME_FIELD} label={label} value={value} />
      ) : suggestions === undefined ? (
        <input type="text" className={NAME_FIELD} aria-label={label} spellCheck={false} autoComplete="off" value={value} onChange={(event) => onChange(event.target.value)} />
      ) : (
        <VariableField className={NAME_FIELD} aria-label={label} value={value} takesVariables={false} suggestions={suggestions} onChange={onChange} />
      )}
    </td>
  );
}

const NAME_FIELD = "rows-field rows-field-name";

function ValueCell({ label, called, value, takesVariables = true, suggestions, onChange }: { label: string; called: string; value: string; takesVariables?: boolean; suggestions?: readonly string[]; onChange: (value: string) => void }) {
  return (
    <td>
      {hasLines(value) ? <LinesField label={label} value={value} /> : <VariableField className="rows-field" aria-label={label} called={called} value={value} takesVariables={takesVariables} suggestions={suggestions ?? []} onChange={onChange} />}
    </td>
  );
}

function RemoveCell({ kind, row, isBlank, onRemove }: { kind: RowsKind | "capture"; row: number; isBlank: boolean; onRemove: () => void }) {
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
function ToolHeading({ className = "", children }: { className?: string; children: string }) {
  return (
    <th scope="col" className={`rows-tool ${className}`.trim()}>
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
  onMove,
}: {
  kind: Exclude<RowsKind, "part">;
  rows: readonly Row[];
  /** The id of the row that the blank one becomes. */
  nextRow: number;
  onChange: (id: number, change: Partial<Omit<Row, "id">>) => void;
  onRemove: (id: number) => void;
  /** Puts it at a position, counted once it is taken out. */
  onMove: (id: number, to: number) => void;
}) {
  const { t } = useTranslation("shell");
  const drag = useRowDrag(rows.length, onMove);
  const isHeader = kind === "header";
  const blank: Row = { id: nextRow, name: "", value: "", enabled: true, description: null };
  return (
    <table className="rows rows-own" data-dragging={drag.isDragging || undefined}>
      <caption className={kind === "parameter" ? "rows-caption" : "visually-hidden"}>{t(`rows.${kind}.caption`)}</caption>
      <thead>
        <tr>
          <ToolHeading className="rows-move">{t("rows.move")}</ToolHeading>
          <ToolHeading>{t("rows.enabled")}</ToolHeading>
          <th scope="col" className="rows-name">
            {t("rows.name")}
          </th>
          <th scope="col">{t("rows.value")}</th>
          <th scope="col" className="rows-about">
            {t("rows.description")}
          </th>
          <ToolHeading>{t("rows.remove")}</ToolHeading>
        </tr>
      </thead>
      <tbody>
        {[...rows, blank].map(({ id, name, value, enabled, description }, at) => {
          const row = at + 1;
          const isBlank = at === rows.length;
          return (
            <tr key={id} data-enabled={enabled} data-row-index={at} data-drop={drag.dropAt(at)}>
              <MoveCell kind={kind} row={row} isBlank={isBlank} onPress={(y) => drag.start(id, at, y)} onMove={(step) => onMove(id, at + step)} />
              <EnabledCell kind={kind} row={row} enabled={isBlank ? null : enabled} onChange={(enabled) => onChange(id, { enabled })} />
              <NameCell label={t(`rows.${kind}.nameOf`, { row })} value={name} {...(isHeader ? { suggestions: HEADER_NAMES } : {})} onChange={(name) => onChange(id, { name })} />
              <ValueCell label={t(`rows.${kind}.valueOf`, { row })} called={name} value={value} {...(isHeader ? { suggestions: valuesOf(name) } : {})} onChange={(value) => onChange(id, { value })} />
              <DescriptionCell kind={kind} row={row} isBlank={isBlank} description={description} onChange={(description) => onChange(id, { description })} />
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
  onMove,
  onChoose,
}: {
  parts: readonly PartRow[];
  nextRow: number;
  onChange: (id: number, change: Partial<Omit<PartRow, "id">>) => void;
  onRemove: (id: number) => void;
  onMove: (id: number, to: number) => void;
  /** Asks for the files of a part. */
  onChoose: (id: number) => void;
}) {
  const { t } = useTranslation("shell");
  const drag = useRowDrag(parts.length, onMove);
  return (
    <table className="rows rows-own rows-parts" data-dragging={drag.isDragging || undefined}>
      <caption className="visually-hidden">{t("rows.part.caption")}</caption>
      <thead>
        <tr>
          <ToolHeading className="rows-move">{t("rows.move")}</ToolHeading>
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
          <th scope="col" className="rows-about">
            {t("rows.description")}
          </th>
          <ToolHeading>{t("rows.remove")}</ToolHeading>
        </tr>
      </thead>
      <tbody>
        {[...parts, { ...BLANK_PART, id: nextRow }].map(({ id, name, value, enabled, description, isFile, file, contentType }, at) => {
          const row = at + 1;
          const isBlank = at === parts.length;
          return (
            <tr key={id} data-enabled={enabled} data-row-index={at} data-drop={drag.dropAt(at)}>
              <MoveCell kind="part" row={row} isBlank={isBlank} onPress={(y) => drag.start(id, at, y)} onMove={(step) => onMove(id, at + step)} />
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
              <DescriptionCell kind="part" row={row} isBlank={isBlank} description={description} onChange={(description) => onChange(id, { description })} />
              <RemoveCell kind="part" row={row} isBlank={isBlank} onRemove={() => onRemove(id)} />
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** What is taken of the answer: the variable that gets each value, and where it is. */
export function CapturesTable({
  captures,
  nextRow,
  onChange,
  onRemove,
}: {
  captures: readonly CaptureRow[];
  nextRow: number;
  onChange: (id: number, change: Partial<Omit<CaptureRow, "id">>) => void;
  onRemove: (id: number) => void;
}) {
  const { t } = useTranslation("shell");
  return (
    <table className="rows">
      <caption className="visually-hidden">{t("rows.capture.caption")}</caption>
      <thead>
        <tr>
          <th scope="col" className="rows-name-part">
            {t("rows.capture.variable")}
          </th>
          <th scope="col" className="rows-kind">
            {t("rows.capture.from")}
          </th>
          <th scope="col">{t("rows.capture.at")}</th>
          <th scope="col" className="rows-type">
            {t("rows.capture.matches")}
          </th>
          <th scope="col" className="rows-secret">
            {t("rows.capture.secret")}
          </th>
          <ToolHeading>{t("rows.remove")}</ToolHeading>
        </tr>
      </thead>
      <tbody>
        {[...captures, { ...BLANK_CAPTURE, id: nextRow }].map(({ id, name, from, at, matches, secret, description }, place) => {
          const row = place + 1;
          return (
            <tr key={id} title={description ?? undefined}>
              <NameCell label={t("rows.capture.nameOf", { row })} value={name} onChange={(name) => onChange(id, { name })} />
              <td>
                <select className="rows-field" aria-label={t("rows.capture.fromOf", { row })} value={from} onChange={(event) => onChange(id, { from: event.target.value as CaptureRow["from"] })}>
                  {CAPTURE_FROM.map((one) => (
                    <option key={one} value={one}>
                      {t(`capture.from.${one}`)}
                    </option>
                  ))}
                </select>
              </td>
              {hasPlace(from) ? <ValueCell label={t("rows.capture.atOf", { row })} called="" takesVariables={false} value={at} onChange={(at) => onChange(id, { at })} /> : <td />}
              <ValueCell label={t("rows.capture.matchesOf", { row })} called="" takesVariables={false} value={matches} onChange={(matches) => onChange(id, { matches })} />
              <td className="rows-secret">
                <input type="checkbox" aria-label={t("rows.capture.secretOf", { row })} checked={secret} onChange={(event) => onChange(id, { secret: event.target.checked })} />
              </td>
              <RemoveCell kind="capture" row={row} isBlank={place === captures.length} onRemove={() => onRemove(id)} />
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
