import { type ReactNode, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { EnvironmentSaysItem_Serialize as EnvironmentSaysItem, EnvironmentTypeItem_Serialize as EnvironmentTypeItem } from "../bindings";
import { asWritten, type EnvironmentForm, formOf, hasClient, isKept, PLACES, problemOf, type VariableRow, withCertificate, withFile, withoutVariable, withVariable } from "../environments";
import { typeName } from "../environmentTexts";
import { seenIn, type SortedBy, sortedBy, viewOf } from "../environmentView";
import { FileField } from "./FileField";
import { Icon } from "./Icons";
import { FormDialog } from "./RequestDialogs";

/** No type has an empty id, and no network profile an empty name. */
const NONE = "";

const SECRET_PLACES = PLACES.filter((place) => place !== "text");

/** The value of a variable, or what stands for it: a secret is never shown, and only what was
 *  typed now is in the page. `isMissing`: the keychain has none for it. */
function ValueField({ label, place, className = "rows-field", isMissing = false, onChange }: { label: string; place: VariableRow; className?: string; isMissing?: boolean; onChange: (change: Partial<Pick<VariableRow, "value" | "secret">>) => void }) {
  const { t } = useTranslation("shell");
  switch (place.place) {
    case "text":
    case "reference":
      return (
        <input
          type="text"
          className={className}
          aria-label={label}
          placeholder={place.place === "reference" ? t("environment.referenceExample") : undefined}
          spellCheck={false}
          autoComplete="off"
          value={place.value}
          onChange={(event) => onChange({ value: event.target.value })}
        />
      );
    case "keychain":
      return (
        <input
          type="password"
          className={className}
          aria-label={label}
          placeholder={t(!isKept(place) ? "environment.askedFirst" : isMissing ? "environment.lacking" : "environment.kept")}
          spellCheck={false}
          autoComplete="off"
          value={place.secret}
          onChange={(event) => onChange({ secret: event.target.value })}
        />
      );
    case "prompt":
      return <span className="variable-note rows-note">{t("environment.asked")}</span>;
    default: {
      const unknown: never = place.place;
      return unknown;
    }
  }
}

/** The name of a column that the rows can be sorted by. */
function SortHeader({ by, className, sort, onSort, children }: { by: SortedBy; className: string; sort: ReturnType<typeof sortedBy>; onSort: (by: SortedBy) => void; children: ReactNode }) {
  const way = sort?.by !== by ? "none" : sort.descending ? "descending" : "ascending";
  return (
    <th scope="col" className={className} aria-sort={way}>
      <button type="button" className="rows-sort" onClick={() => onSort(by)}>
        {children}
        {way !== "none" && <Icon name={way} />}
      </button>
    </th>
  );
}

/** The variables, which are looked for and sorted only to be seen: the form, and so the file, has
 *  them as it had them. */
function VariablesTable({ form, missing, onChange }: { form: EnvironmentForm; missing: readonly string[]; onChange: (change: (now: EnvironmentForm) => EnvironmentForm) => void }) {
  const { t } = useTranslation("shell");
  const [view, setView] = useState(() => viewOf(form, "", null));
  // From the start or not at all: nothing moves as the first one is written.
  const [canSearch] = useState(form.variables.length > 0);
  const seen = seenIn(form, view);
  // With fewer rows it keeps its height: the dialog is centered, and the field would move.
  const rows = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState<number>();
  const search = (query: string) => {
    if (query === "") setHeight(undefined);
    else if (view.query === "") setHeight(rows.current?.offsetHeight);
    setView(viewOf(form, query, view.sort));
  };
  const sort = (by: SortedBy) => setView(viewOf(form, view.query, sortedBy(by, view.sort)));
  const blank: VariableRow = { id: form.nextRow, name: "", place: "text", value: "", secret: "", kept: null };
  const table = (
    <table className="rows rows-framed">
      <caption className="visually-hidden">{t("environment.variables")}</caption>
      <thead>
        <tr>
          <SortHeader by="name" className="rows-name" sort={view.sort} onSort={sort}>
            {t("rows.name")}
          </SortHeader>
          <SortHeader by="place" className="rows-place" sort={view.sort} onSort={sort}>
            {t("environment.place")}
          </SortHeader>
          <th scope="col">{t("rows.value")}</th>
          <th scope="col" className="rows-tool">
            <span className="visually-hidden">{t("rows.remove")}</span>
          </th>
        </tr>
      </thead>
      <tbody>
        {[...seen, blank].map((one, at) => {
          const row = at + 1;
          const write = (change: Parameters<typeof withVariable>[2]) => onChange((now) => withVariable(now, one.id, change));
          return (
            <tr key={one.id}>
              <td>
                <input
                  type="text"
                  className="rows-field rows-field-name"
                  aria-label={t("environment.nameOf", { row })}
                  spellCheck={false}
                  autoComplete="off"
                  value={one.name}
                  onChange={(event) => write({ name: event.target.value })}
                />
              </td>
              <td>
                <select className="rows-field" aria-label={t("environment.placeOf", { row })} value={one.place} onChange={(event) => write({ place: PLACES.find((place) => place === event.target.value) ?? "text" })}>
                  {PLACES.map((place) => (
                    <option key={place} value={place}>
                      {t(`environment.places.${place}`)}
                    </option>
                  ))}
                </select>
              </td>
              <td>
                <ValueField label={t("environment.valueOf", { row })} place={one} isMissing={one.kept !== null && missing.includes(one.kept)} onChange={write} />
              </td>
              <td className="rows-tool">
                {at < seen.length && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={t("environment.removeOf", { row })}
                    title={t("rows.remove")}
                    onClick={(event) => {
                      // The focus goes to the row that takes its place: there is always one.
                      event.currentTarget.closest("tr")?.nextElementSibling?.querySelector<HTMLElement>(".rows-field-name")?.focus();
                      onChange((now) => withoutVariable(now, one.id));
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
  if (!canSearch) return table;
  return (
    <>
      <div className="tree-filter field-filter">
        <Icon name="search" />
        <input
          type="text"
          className="tree-filter-field"
          aria-label={t("environment.search")}
          placeholder={t("environment.search")}
          spellCheck={false}
          autoComplete="off"
          value={view.query}
          onChange={(event) => search(event.target.value)}
          onKeyDown={(event) => {
            // It saves nothing, and Escape closes the dialog only with nothing written here.
            if (event.key === "Enter" && !event.ctrlKey && !event.metaKey) event.preventDefault();
            if (event.key !== "Escape" || view.query === "") return;
            event.preventDefault();
            search("");
          }}
        />
        <span className="field-help" role="status">
          {view.query.trim() !== "" && t("environment.found", { count: seen.length, total: form.variables.length })}
        </span>
      </div>
      <div ref={rows} style={{ minHeight: height }}>
        {table}
      </div>
    </>
  );
}

/** Where the password of the client key is, which is not in the file. */
function KeyPasswordField({ form: { keyPassword }, onChange }: { form: EnvironmentForm; onChange: (change: Partial<EnvironmentForm>) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const write = (change: Partial<VariableRow>) => onChange({ keyPassword: { ...keyPassword, ...change } });
  return (
    <div className="field-row field-row-even">
      <div className="field">
        <label htmlFor={id}>{t("environment.keyPasswordPlace")}</label>
        <select id={id} className="input" value={keyPassword.place} onChange={(event) => write({ place: SECRET_PLACES.find((place) => place === event.target.value) ?? "prompt" })}>
          {SECRET_PLACES.map((place) => (
            <option key={place} value={place}>
              {t(`environment.places.${place}`)}
            </option>
          ))}
        </select>
      </div>
      {keyPassword.place !== "prompt" && (
        <div className="field">
          <span className="field-label">{t("environment.keyPassword")}</span>
          <ValueField label={t("environment.keyPassword")} place={keyPassword} className="input" onChange={write} />
        </div>
      )}
    </div>
  );
}

/** Whom its servers are verified by, and who this side is for them. */
function TlsFields({ form, onChange, onChoose }: { form: EnvironmentForm; onChange: (change: Partial<EnvironmentForm>) => void; onChoose: () => Promise<string | null> }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [isOpen] = useState(form.authorities !== "" || form.clientCertificate !== "" || form.clientKey !== "" || form.unverified);
  const choose = async (put: (file: string) => Partial<EnvironmentForm>) => {
    const file = await onChoose();
    if (file !== null) onChange(put(file));
  };
  return (
    <details className="field-group" open={isOpen}>
      <summary>{t("environment.tls")}</summary>
      <div className="field">
        <label htmlFor={`${id}-authorities`}>{t("environment.authorities")}</label>
        <textarea id={`${id}-authorities`} className="input input-code" rows={2} aria-describedby={`${id}-authorities-help`} spellCheck={false} value={form.authorities} onChange={(event) => onChange({ authorities: event.target.value })} />
        <div className="field-actions">
          <button type="button" className="button" aria-label={t("environment.chooseAuthority")} onClick={() => void choose((file) => ({ authorities: withFile(form.authorities, file) }))}>
            {t("request.chooseFile")}
          </button>
        </div>
        <p id={`${id}-authorities-help`} className="field-help">
          {t("environment.authoritiesHelp")}
        </p>
      </div>
      <div className="field-row field-row-even">
        <div className="field">
          <span className="field-label">{t("environment.clientCertificate")}</span>
          <FileField
            label={t("environment.clientCertificate")}
            choose={t("environment.chooseClientCertificate")}
            value={form.clientCertificate}
            describedBy={`${id}-client`}
            onChange={(clientCertificate) => onChange({ clientCertificate })}
            onChoose={() => void choose((file) => withCertificate(form, asWritten(file)))}
          />
        </div>
        <div className="field">
          <span className="field-label">{t("environment.clientKey")}</span>
          <FileField label={t("environment.clientKey")} choose={t("environment.chooseClientKey")} value={form.clientKey} describedBy={`${id}-client`} onChange={(clientKey) => onChange({ clientKey })} onChoose={() => void choose((file) => ({ clientKey: asWritten(file) }))} />
        </div>
      </div>
      <p id={`${id}-client`} className="field-help">
        {t("environment.clientHelp")}
      </p>
      {hasClient(form) && <KeyPasswordField form={form} onChange={onChange} />}
      <div className="field">
        <div className="check-field">
          <input id={`${id}-unverified`} type="checkbox" className="checkbox" checked={form.unverified} aria-describedby={form.unverified ? `${id}-unverified-help` : undefined} onChange={(event) => onChange({ unverified: event.target.checked })} />
          <label htmlFor={`${id}-unverified`}>{t("environment.doNotVerify")}</label>
        </div>
        {form.unverified && (
          <p id={`${id}-unverified-help`} className="field-error">
            {t("unverified.why")}
          </p>
        )}
      </div>
    </details>
  );
}

/** An environment: its name, its type, its variables and where its secrets may go. */
export function EnvironmentDialog({
  id: environment,
  says,
  missing,
  types,
  tunnels,
  onChooseFile,
  onSave,
  onDelete,
  onCancel,
}: {
  id: string;
  /** What its file said when the dialog opened: it is saved over that, and over nothing else. */
  says: EnvironmentSaysItem;
  /** The variables whose secret goes in the keychain, and is not there. */
  missing: readonly string[];
  types: readonly EnvironmentTypeItem[];
  /** The network profiles that there are, by name. */
  tunnels: readonly string[];
  /** The whole path of a file; `null` when none was chosen. */
  onChooseFile: () => Promise<string | null>;
  /** Says why it could not be saved, in words; `null` when it was. */
  onSave: (form: EnvironmentForm) => Promise<string | null>;
  onDelete: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [form, setForm] = useState(() => formOf(says));
  const change = (some: Partial<EnvironmentForm>) => setForm((now) => ({ ...now, ...some }));
  const problem = problemOf(form);
  const wrong = problem === null ? null : problem.kind === "noName" ? t("environment.noName") : t("environment.twice", { name: problem.name });
  const lacking = form.variables.filter((row) => isKept(row) && row.kept !== null && missing.includes(row.kept)).map(({ name }) => name);
  const isOther = form.label !== NONE && !types.some((type) => type.id === form.label);
  return (
    <FormDialog
      title={t("environment.editTitle", { name: says.name ?? environment })}
      size="lg"
      confirm={t("environment.save")}
      ready={problem === null}
      start={
        <button type="button" className="button dialog-start" onClick={onDelete}>
          {t("environment.delete")}
        </button>
      }
      onConfirm={() => onSave(form)}
      onCancel={onCancel}
    >
      <div className="field-row">
        <div className="field">
          <label htmlFor={`${id}-name`}>{t("dialog.name")}</label>
          <input id={`${id}-name`} type="text" className="input" data-autofocus spellCheck={false} autoComplete="off" placeholder={environment} value={form.name} onChange={(event) => change({ name: event.target.value })} />
        </div>
        <div className="field">
          <label htmlFor={`${id}-type`}>{t("environment.type")}</label>
          <select id={`${id}-type`} className="input" value={form.label} onChange={(event) => change({ label: event.target.value })}>
            <option value={NONE}>{t("environment.noType")}</option>
            {types.map((type) => (
              <option key={type.id} value={type.id}>
                {typeName(t, type)}
              </option>
            ))}
            {/* As its file has it: another way of writing one of them, or only a label. */}
            {isOther && <option value={form.label}>{form.label}</option>}
          </select>
        </div>
      </div>
      <div className="field">
        <span className="field-label">{t("environment.variables")}</span>
        <VariablesTable form={form} missing={missing} onChange={setForm} />
        {/* Known only once the keychain answers: it is there from the start, to be read aloud. */}
        <div role="status">{lacking.length > 0 && <p className="dialog-warning">{t("environment.missing", { names: lacking.join(", ") })}</p>}</div>
        {wrong !== null && (
          <p className="field-error" role="alert">
            {wrong}
          </p>
        )}
        <p className="field-help">{t("environment.variablesHelp", { example: "{{name}}" })}</p>
      </div>
      <div className="field">
        <div className="check-field">
          <input id={`${id}-limited`} type="checkbox" className="checkbox" checked={form.limited} onChange={(event) => change({ limited: event.target.checked })} />
          <label htmlFor={`${id}-limited`}>{t("environment.limited")}</label>
        </div>
        {form.limited && (
          <>
            <textarea
              className="input input-code"
              rows={3}
              aria-label={t("environment.hosts")}
              aria-describedby={`${id}-hosts`}
              spellCheck={false}
              value={form.hosts}
              onChange={(event) => change({ hosts: event.target.value })}
            />
            <p id={`${id}-hosts`} className="field-help">
              {t(form.hosts.trim() === "" ? "environment.nowhere" : "environment.hostsHelp")}
            </p>
          </>
        )}
      </div>
      <div className="field">
        <label htmlFor={`${id}-tunnel`}>{t("environment.tunnel")}</label>
        <select id={`${id}-tunnel`} className="input" aria-describedby={`${id}-tunnel-help`} value={form.tunnel} onChange={(event) => change({ tunnel: event.target.value })}>
          <option value={NONE}>{t("environment.directly")}</option>
          {tunnels.map((tunnel) => (
            <option key={tunnel} value={tunnel}>
              {tunnel}
            </option>
          ))}
          {/* As its file has it: with a variable, or one that is not there. */}
          {form.tunnel !== NONE && !tunnels.includes(form.tunnel) && <option value={form.tunnel}>{form.tunnel}</option>}
        </select>
        <p id={`${id}-tunnel-help`} className="field-help">
          {t("environment.tunnelHelp")}
        </p>
      </div>
      <TlsFields form={form} onChange={change} onChoose={onChooseFile} />
      <div className="field">
        <label htmlFor={`${id}-description`}>{t("environment.description")}</label>
        <input id={`${id}-description`} type="text" className="input" value={form.description} onChange={(event) => change({ description: event.target.value })} />
      </div>
    </FormDialog>
  );
}
