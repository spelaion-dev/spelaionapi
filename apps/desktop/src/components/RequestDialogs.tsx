import { type FormEvent, type ReactNode, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TreeItemItem, WhereItem } from "../bindings";
import { canGoIn, isTeam, namesTo, parentOf, type Tree } from "../tree";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** Does what was asked and says why it could not, in words; `null` when it is done. */
type Act<T extends readonly unknown[]> = (...asked: T) => Promise<string | null>;

/** A dialog with a form, that stays while what it asked for could not be done. */
export function FormDialog({
  title,
  description,
  size = "sm",
  confirm,
  ready,
  start,
  onConfirm,
  onCancel,
  children,
}: {
  title: string;
  description?: string;
  size?: "sm" | "md" | "lg";
  confirm: string;
  ready: boolean;
  /** At the other end of its actions. */
  start?: ReactNode;
  onConfirm: Act<[]>;
  onCancel: () => void;
  children: ReactNode;
}) {
  const { t } = useTranslation("shell");
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !ready) return;
    setBusy(true);
    setFailure(await onConfirm());
    setBusy(false);
  };
  return (
    <Dialog title={title} size={size} onCancel={onCancel} {...(description === undefined ? {} : { description })}>
      <form className="form" onSubmit={(event) => void submit(event)}>
        {children}
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          {start}
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={busy || !ready}>
            {confirm}
          </button>
        </div>
      </form>
    </Dialog>
  );
}

function NameField({ label, value, focus, onChange }: { label: string; value: string; focus: boolean; onChange: (value: string) => void }) {
  const id = useId();
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        type="text"
        className="input"
        data-autofocus={focus || undefined}
        spellCheck={false}
        autoComplete="off"
        value={value}
        onFocus={(event) => event.target.select()}
        onChange={(event) => onChange(event.target.value)}
      />
    </div>
  );
}

/** Asks for a name: a new folder's, or another one for what has one. */
export function NameDialog({ title, initial, confirm, onName, onCancel }: { title: string; initial: string; confirm: string; onName: Act<[name: string]>; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const [name, setName] = useState(initial);
  return (
    <FormDialog title={title} confirm={confirm} ready={name.trim() !== ""} onConfirm={() => onName(name)} onCancel={onCancel}>
      <NameField label={t("dialog.name")} value={name} focus onChange={setName} />
    </FormDialog>
  );
}

/** A folder as an option of a list, with those it is in. */
function FolderOptions({ tree, able = () => true }: { tree: Tree; able?: (id: string) => boolean }) {
  return tree.folders.map(({ id }) => (
    <option key={id} value={id} disabled={!able(id)}>
      {namesTo(tree, id).join(" / ")}
    </option>
  ));
}

/** No folder has an empty id: out of them all, or a new collection. */
const NONE = "";

/** "Move to…": with the keyboard, what dragging `items` to a folder does. */
export function MoveDialog({ tree, items, title, onMove, onCancel }: { tree: Tree; items: readonly TreeItemItem[]; title: string; onMove: Act<[inside: string | null]>; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [inside, setInside] = useState(parentOf(items[0]?.id ?? "") ?? NONE);
  const target = inside === NONE ? null : inside;
  return (
    <FormDialog title={title} confirm={t("tree.moveConfirm")} ready={canGoIn(items, target)} onConfirm={() => onMove(target)} onCancel={onCancel}>
      <div className="field">
        <label htmlFor={id}>{t("dialog.folder")}</label>
        <select id={id} className="input" data-autofocus value={inside} onChange={(event) => setInside(event.target.value)}>
          {items.every(({ kind }) => kind === "folder") && (
            <option value={NONE} disabled={!canGoIn(items, null)}>
              {t("tree.outside")}
            </option>
          )}
          <FolderOptions tree={tree} able={(one) => canGoIn(items, one)} />
        </select>
      </div>
    </FormDialog>
  );
}

/** Asks where a new request is saved, and with which name. */
export function SaveDialog({
  tree,
  folder,
  name: suggested,
  credentials: asked,
  onSave,
  onCancel,
}: {
  tree: Tree;
  /** The one it is offered in; `null` for the first one. */
  folder: string | null;
  name: string;
  /** The headers and parameters whose credential would go to the file as text. */
  credentials: () => Promise<readonly string[]>;
  onSave: Act<[place: WhereItem, name: string]>;
  onCancel: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [name, setName] = useState(suggested);
  const [inside, setInside] = useState(folder ?? tree.folders.find(({ id }) => !isTeam(id))?.id ?? NONE);
  const [collection, setCollection] = useState("");
  const [credentials, setCredentials] = useState<readonly string[]>([]);
  // The tab does not change behind the dialog.
  useEffect(() => void asked().then(setCredentials), []);
  const isNew = inside === NONE;
  const place: WhereItem = isNew ? { kind: "newCollection", name: collection } : { kind: "folder", id: inside };
  return (
    <FormDialog
      title={t("save.title")}
      description={t("save.text")}
      confirm={t("save.confirm")}
      ready={name.trim() !== "" && (!isNew || collection.trim() !== "")}
      onConfirm={() => onSave(place, name)}
      onCancel={onCancel}
    >
      <NameField label={t("dialog.name")} value={name} focus onChange={setName} />
      {tree.folders.length > 0 && (
        <div className="field">
          <label htmlFor={id}>{t("dialog.folder")}</label>
          <select id={id} className="input" value={inside} onChange={(event) => setInside(event.target.value)}>
            <FolderOptions tree={tree} able={(one) => !isTeam(one)} />
            <option value={NONE}>{t("save.newCollection")}</option>
          </select>
        </div>
      )}
      {credentials.length > 0 && <p className="dialog-warning">{t("save.credentials", { names: credentials.join(", ") })}</p>}
      {isNew && <NameField label={t("save.collection")} value={collection} focus={false} onChange={setCollection} />}
    </FormDialog>
  );
}
