import { type ReactNode, useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  type AuthMethodItem,
  commands,
  type NetworkProfileItem_Serialize as NetworkProfileItem,
  type OpenProfileItem_Serialize as OpenProfileItem,
  type ProfilesFolderItem_Serialize as ProfilesFolderItem,
  type ProfilesTeamItem,
  type UsedByItem_Serialize as UsedByItem,
} from "../bindings";
import { errorText, fileProblemText, profileErrorText, tunnelProblemText } from "../errorText";
import {
  type AuthStep,
  formOf,
  type HopForm,
  isKept,
  moved,
  newForm,
  newHop,
  PASSWORD_PLACES,
  type PasswordForm,
  type ProfileForm,
  type ProfileProblem,
  problemOf,
  PROXY_KINDS,
  type ProxyForm,
  savedOf,
  takesPassword,
  usualPort,
  withProxy,
} from "../networkProfiles";
import { ConfirmDialog } from "./ConfirmDialog";
import { Dialog } from "./Dialog";
import { FileField } from "./FileField";
import { Icon } from "./Icons";
import { FormDialog } from "./RequestDialogs";

/** No team's folder has an empty id. */
const OWN = "";

type Edited = { readonly profile: NetworkProfileItem; readonly team: ProfilesTeamItem | null; readonly opened: OpenProfileItem };

type View = { readonly kind: "list" } | { readonly kind: "new" } | ({ readonly kind: "edit" | "delete" } & Edited);

/** An environment, and the team that it is of. */
function useNamed() {
  const { t } = useTranslation("shell");
  return ({ environment, team }: UsedByItem) => (team === null ? environment : t("networkProfiles.ofTeam", { name: environment, team }));
}

/** The network profiles of the person and of the teams: a list, the editor of one, and the question
 *  before one is deleted. A profile is a file of SpelaionDB and SpelaionSSH too: the core writes only
 *  what is changed here, and keeps the rest. */
export function NetworkProfilesDialog({ onChanged, onClose }: { onChanged: () => void; onClose: () => void }) {
  const { t } = useTranslation("shell");
  const [folders, setFolders] = useState<readonly ProfilesFolderItem[] | null>(null);
  const [view, setView] = useState<View>({ kind: "list" });
  const [failure, setFailure] = useState<string | null>(null);

  const read = useCallback(async () => {
    const result = await commands.listNetworkProfiles();
    if (result.status === "ok") setFolders(result.data);
    else setFailure(errorText(t, result.error));
  }, [t]);
  useEffect(() => void read(), [read]);

  const back = () => {
    setView({ kind: "list" });
    setFailure(null);
    void read();
  };
  const done = () => {
    onChanged();
    back();
  };
  const edit = async (profile: NetworkProfileItem, team: ProfilesTeamItem | null) => {
    const result = await commands.openNetworkProfile(profile.id);
    if (result.status === "ok") {
      setFailure(null);
      setView({ kind: "edit", profile, team, opened: result.data });
      return;
    }
    // After reading: what is there now may say why.
    await read();
    setFailure(profileErrorText(t, result.error));
  };

  switch (view.kind) {
    case "new": {
      const teams = (folders ?? []).flatMap(({ team }) => (team === null ? [] : [team]));
      return <ProfileEditor key="new" edited={null} teams={teams} onDone={done} onCancel={back} onDelete={() => undefined} />;
    }
    case "edit":
      return <ProfileEditor key={view.profile.id} edited={view} teams={[]} onDone={done} onCancel={back} onDelete={() => setView({ ...view, kind: "delete" })} />;
    case "delete":
      return <DeleteDialog edited={view} onDone={done} onFailed={setFailure} onCancel={back} />;
    case "list":
      return (
        <Dialog title={t("networkProfiles.title")} description={t("networkProfiles.intro")} size="lg" onCancel={onClose}>
          {folders?.every(({ profiles, problems }) => profiles.length === 0 && problems.length === 0) && <p className="dialog-text">{t("networkProfiles.empty")}</p>}
          {folders?.map((folder) => (
            <FolderProfiles key={folder.team?.id ?? OWN} folder={folder} isOnly={folders.length === 1} onEdit={(profile) => void edit(profile, folder.team)} />
          ))}
          {failure !== null && (
            <p className="dialog-error" role="alert">
              <Icon name="error" />
              <span>{failure}</span>
            </p>
          )}
          <div className="dialog-actions">
            {folders !== null && (
              <button type="button" className="button dialog-start" onClick={() => setView({ kind: "new" })}>
                <Icon name="add" />
                {t("networkProfiles.new")}
              </button>
            )}
            <button type="button" className="button button-primary" data-autofocus onClick={onClose}>
              {t("networkProfiles.done")}
            </button>
          </div>
        </Dialog>
      );
    default: {
      const unknown: never = view;
      return unknown;
    }
  }
}

function FolderProfiles({ folder: { team, profiles, problems }, isOnly, onEdit }: { folder: ProfilesFolderItem; isOnly: boolean; onEdit: (profile: NetworkProfileItem) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  if (profiles.length === 0 && problems.length === 0) return null;
  const title = team === null ? t("networkProfiles.own") : t("environment.ofTeam", { team: team.name });
  return (
    <section className="dialog-group" aria-labelledby={id}>
      <h3 id={id} className={isOnly ? "visually-hidden" : "editor-title"}>
        {title}
      </h3>
      <ul className="profile-list">
        {profiles.map((profile) => (
          <ProfileRow key={profile.id} profile={profile} onEdit={() => onEdit(profile)} />
        ))}
      </ul>
      {problems.map((problem, at) => (
        <p key={at} className="field-error">
          <Icon name="error" />
          {fileProblemText(t, problem)}
        </p>
      ))}
    </section>
  );
}

function ProfileRow({ profile, onEdit }: { profile: NetworkProfileItem; onEdit: () => void }) {
  const { t } = useTranslation("shell");
  const { name, proxy, hops, problem, notUsed, usedBy } = profile;
  const way = [...(proxy === null ? [] : [t("networkProfiles.proxyPart", { address: proxy })]), ...hops];
  return (
    <li className="profile-row">
      <div className="profile-text">
        <span className="profile-name">{name}</span>
        {problem !== null ? <span className="field-error">{t("networkProfiles.broken", { detail: fileProblemText(t, problem) })}</span> : way.length > 0 && <span className="profile-way">{way.join(" → ")}</span>}
        {notUsed !== null && <span className="field-help">{t("networkProfiles.notUsed", { problem: tunnelProblemText(t, notUsed) })}</span>}
        {usedBy.length > 0 && <span className="field-help">{t("networkProfiles.usedBy", { number: usedBy.length })}</span>}
      </div>
      {problem === null && (
        <button type="button" className="button" aria-label={t("networkProfiles.editNamed", { name })} onClick={onEdit}>
          {t("networkProfiles.edit")}
        </button>
      )}
    </li>
  );
}

function DeleteDialog({ edited: { profile, team }, onDone, onFailed, onCancel }: { edited: Edited; onDone: () => void; onFailed: (why: string) => void; onCancel: () => void }) {
  const { t } = useTranslation("shell");
  const named = useNamed();
  const { name, usedBy } = profile;
  const title = t("networkProfiles.deleteTitle");
  if (usedBy.length > 0) {
    return (
      <Dialog title={title} size="sm" onCancel={onCancel}>
        <p className="dialog-text">{t("networkProfiles.inUse", { name, environments: usedBy.map(named).join(", ") })}</p>
        <div className="dialog-actions">
          <button type="button" className="button button-primary" data-autofocus onClick={onCancel}>
            {t("dialog.close")}
          </button>
        </div>
      </Dialog>
    );
  }
  const remove = async () => {
    const result = await commands.deleteNetworkProfile(profile.id);
    onDone();
    if (result.status === "error") onFailed(profileErrorText(t, result.error));
  };
  const text = t("networkProfiles.deleteText", { name });
  return (
    <ConfirmDialog
      title={title}
      text={team === null ? text : `${text} ${t("networkProfiles.deleteTeams", { team: team.name })}`}
      confirm={t("networkProfiles.deleteConfirm")}
      cancel={t("dialog.cancel")}
      onConfirm={() => void remove()}
      onCancel={onCancel}
    />
  );
}

/** A text field with its name, and why it is wrong or what it is for. */
function TextField({
  id,
  label,
  value,
  help,
  wrong,
  placeholder,
  secret = false,
  ...rest
}: {
  id: string;
  label: string;
  value: string;
  help?: string | undefined;
  wrong?: string | null;
  placeholder?: string | undefined;
  secret?: boolean;
  "data-autofocus"?: boolean;
  onChange: (value: string) => void;
}) {
  const { onChange, ...input } = rest;
  const note = wrong ?? help;
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        {...input}
        id={id}
        type={secret ? "password" : "text"}
        className="input"
        placeholder={placeholder}
        aria-invalid={wrong ? true : undefined}
        aria-describedby={note ? `${id}-note` : undefined}
        spellCheck={false}
        autoComplete="off"
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
      {note && (
        <p id={`${id}-note`} className={wrong ? "field-error" : "field-help"}>
          {note}
        </p>
      )}
    </div>
  );
}

/** A place up and a place down, for `item`. */
function MoveButtons({ item, at, count, onMove }: { item: string; at: number; count: number; onMove: (by: -1 | 1) => void }) {
  const { t } = useTranslation("shell");
  const [up, down] = [t("networkProfiles.moveUp", { item }), t("networkProfiles.moveDown", { item })];
  return (
    <>
      <button type="button" className="icon-button" aria-label={up} title={up} aria-disabled={at === 0} onClick={() => onMove(-1)}>
        <Icon name="previous" />
      </button>
      <button type="button" className="icon-button" aria-label={down} title={down} aria-disabled={at === count - 1} onClick={() => onMove(1)}>
        <Icon name="next" />
      </button>
    </>
  );
}

/** The ways to log in to a hop: each one that is on is tried, in the order of the list. */
function MethodList({ steps, first, wrong, onChange }: { steps: readonly AuthStep[]; first: string; wrong: string | null; onChange: (steps: readonly AuthStep[]) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const name = (method: AuthMethodItem) => t(`networkProfiles.methods.${method}`);
  return (
    <fieldset className="method-list" aria-describedby={wrong === null ? undefined : `${id}-wrong`}>
      <legend className="field-label">{t("networkProfiles.authOrder")}</legend>
      <ol>
        {steps.map(({ method, on }, at) => (
          <li key={method} className="method-row">
            <div className="check-field">
              <input id={at === 0 ? first : `${id}-${method}`} type="checkbox" className="checkbox" checked={on} onChange={(event) => onChange(steps.map((step) => (step.method === method ? { method, on: event.target.checked } : step)))} />
              <label htmlFor={at === 0 ? first : `${id}-${method}`}>{name(method)}</label>
            </div>
            <MoveButtons item={name(method)} at={at} count={steps.length} onMove={(by) => onChange(moved(steps, at, by))} />
          </li>
        ))}
      </ol>
      {wrong !== null && (
        <p id={`${id}-wrong`} className="field-error">
          {wrong}
        </p>
      )}
    </fieldset>
  );
}

/** Where a password is: one that is in the keychain is never shown, and only what is typed now is
 *  in the page. */
function PasswordFields({ id, of, wrong, onChange }: { id: string; of: HopForm | ProxyForm; wrong: string | null; onChange: (password: PasswordForm) => void }) {
  const { t } = useTranslation("shell");
  const { password } = of;
  const change = (some: Partial<PasswordForm>) => onChange({ ...password, ...some });
  return (
    <div className="field-row field-row-even">
      <div className="field">
        <label htmlFor={`${id}-place`}>{t("networkProfiles.password")}</label>
        <select id={`${id}-place`} className="input" value={password.place} onChange={(event) => change({ place: PASSWORD_PLACES.find((place) => place === event.target.value) ?? "prompt" })}>
          {PASSWORD_PLACES.map((place) => (
            <option key={place} value={place}>
              {t(`networkProfiles.places.${place}`)}
            </option>
          ))}
        </select>
      </div>
      {password.place === "keychain" && (
        <TextField id={id} label={t("networkProfiles.passwordKept")} secret placeholder={t(isKept(of, password) ? "environment.kept" : "environment.askedFirst")} value={password.secret} onChange={(secret) => change({ secret })} />
      )}
      {password.place === "reference" && (
        <TextField id={id} label={t("networkProfiles.passwordReference")} placeholder={t("environment.referenceExample")} help={t("networkProfiles.passwordHelp")} wrong={wrong} value={password.reference} onChange={(reference) => change({ reference })} />
      )}
    </div>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section className="editor-group" aria-labelledby={id}>
      <h3 id={id} className="editor-title">
        {title}
      </h3>
      {children}
    </section>
  );
}

/** One profile: its proxy, its hops in order, and how long each one may take. `edited`: the one that
 *  there is, or `null` for a new one, which can go in a folder of `teams`. */
function ProfileEditor({
  edited,
  teams,
  onDone,
  onCancel,
  onDelete,
}: {
  edited: Edited | null;
  teams: readonly ProfilesTeamItem[];
  onDone: () => void;
  onCancel: () => void;
  onDelete: () => void;
}) {
  const { t } = useTranslation("shell");
  const named = useNamed();
  const id = useId();
  const [inside, setInside] = useState(OWN);
  const [form, setForm] = useState<ProfileForm>(() => (edited === null ? newForm() : formOf(edited.opened.says, edited.profile.name)));
  const [problem, setProblem] = useState<ProfileProblem | null>(null);
  const [notChosen, setNotChosen] = useState<string | null>(null);
  const other = edited?.opened.other ?? null;
  const isTeams = edited === null ? inside !== OWN : edited.team !== null;

  const change = (next: (now: ProfileForm) => ProfileForm) => {
    setForm(next);
    setProblem(null);
  };
  const set = (some: Partial<ProfileForm>) => change((now) => ({ ...now, ...some }));
  const setHop = (hop: HopForm, some: Partial<HopForm>) => change((now) => ({ ...now, hops: now.hops.map((one) => (one.id === hop.id ? { ...one, ...some } : one)) }));

  /** The id of the field that is wrong, or of the one where a list starts. */
  const at = (field: ProfileProblem["field"], hop?: number) => `${id}-${field}${hop === undefined ? "" : `-${form.hops[hop]?.id}`}`;
  const wrongIn = (field: ProfileProblem["field"], hop?: number): string | null => {
    if (problem?.field !== field || ("hop" in problem && problem.hop !== hop)) return null;
    return t(`networkProfiles.wrong.${field}`);
  };
  const looked = useRef<ProfileProblem | null>(null);
  useEffect(() => {
    if (problem === looked.current) return;
    looked.current = problem;
    if (problem !== null) document.getElementById(at(problem.field, "hop" in problem ? problem.hop : undefined))?.focus();
  });

  const save = async (): Promise<string | null> => {
    const wrong = problemOf(form, other);
    setProblem(wrong);
    if (wrong !== null) return null;
    const { says, passwords } = savedOf(form);
    const result = edited === null ? await commands.createNetworkProfile(inside === OWN ? null : inside, form.name.trim(), says, passwords) : await commands.saveNetworkProfile(edited.profile.id, edited.opened.revision, says, passwords);
    if (result.status === "error") return profileErrorText(t, result.error);
    onDone();
    return null;
  };
  const chooseKey = async (hop: HopForm) => {
    const result = await commands.chooseKeyFile();
    setNotChosen(result.status === "error" ? errorText(t, result.error) : null);
    if (result.status === "ok" && result.data !== null) setHop(hop, { identityFile: result.data });
  };

  const { proxy, hops } = form;
  const usedBy = edited?.profile.usedBy ?? [];
  const title = edited === null ? t("networkProfiles.newTitle") : t("networkProfiles.editTitle", { name: edited.profile.name });
  const start = edited !== null && (
    <button type="button" className="button dialog-start" onClick={onDelete}>
      {t("networkProfiles.delete")}
    </button>
  );
  const uses = usedBy.length > 0 && <p className="field-help">{t("networkProfiles.usedByList", { environments: usedBy.map(named).join(", ") })}</p>;
  if (other?.kubernetes) {
    // The files say nothing else beside it: there is nothing to change here.
    return (
      <Dialog title={title} size="md" onCancel={onCancel}>
        <p className="dialog-text">{t("networkProfiles.kubernetes")}</p>
        {uses}
        <div className="dialog-actions">
          {start}
          <button type="button" className="button button-primary" data-autofocus onClick={onCancel}>
            {t("dialog.close")}
          </button>
        </div>
      </Dialog>
    );
  }
  return (
    <FormDialog title={title} description={t(edited === null ? "networkProfiles.sharedNew" : "networkProfiles.shared")} size="lg" confirm={t(edited === null ? "networkProfiles.create" : "networkProfiles.save")} ready start={start} onConfirm={save} onCancel={onCancel}>
      {edited === null ? (
        <TextField id={at("name")} label={t("dialog.name")} value={form.name} data-autofocus help={t("networkProfiles.nameHelp")} wrong={wrongIn("name")} onChange={(name) => set({ name })} />
      ) : (
        <p className="field-help">{t("networkProfiles.nameFixed")}</p>
      )}
      {uses}
      {teams.length > 0 && (
        <div className="field">
          <label htmlFor={`${id}-inside`}>{t("networkProfiles.inside")}</label>
          <select id={`${id}-inside`} className="input" value={inside} onChange={(event) => setInside(event.target.value)}>
            <option value={OWN}>{t("networkProfiles.insideOwn")}</option>
            {teams.map((team) => (
              <option key={team.id} value={team.id}>
                {t("networkProfiles.insideTeams", { team: team.name })}
              </option>
            ))}
          </select>
        </div>
      )}
      {other !== null && other.before !== null && <p className="field-help">{t("networkProfiles.before", { program: other.before })}</p>}
      {other?.ssm && <p className="field-help">{t("networkProfiles.ssm")}</p>}

      {!other?.ssm && (
        <Group title={t("networkProfiles.proxy")}>
          <div className="check-field">
            <input id={`${id}-proxy`} type="checkbox" className="checkbox" data-autofocus={edited !== null || undefined} checked={proxy !== null} onChange={(event) => change((now) => (event.target.checked ? withProxy(now, {}) : { ...now, proxy: null }))} />
            <label htmlFor={`${id}-proxy`}>{t("networkProfiles.throughProxy")}</label>
          </div>
          {proxy !== null && (
            <>
              <div className="field-row profile-proxy">
                <div className="field">
                  <label htmlFor={`${id}-kind`}>{t("networkProfiles.proxyKind")}</label>
                  <select id={`${id}-kind`} className="input" value={proxy.kind} onChange={(event) => change((now) => withProxy(now, { kind: PROXY_KINDS.find((kind) => kind === event.target.value) ?? "socks5" }))}>
                    {PROXY_KINDS.map((kind) => (
                      <option key={kind} value={kind}>
                        {t(`networkProfiles.kinds.${kind}`)}
                      </option>
                    ))}
                  </select>
                </div>
                <TextField id={at("proxyHost")} label={t("networkProfiles.host")} value={proxy.host} wrong={wrongIn("proxyHost")} onChange={(host) => change((now) => withProxy(now, { host }))} />
                <TextField id={at("proxyPort")} label={t("networkProfiles.port")} value={proxy.port} placeholder={String(usualPort(proxy.kind))} wrong={wrongIn("proxyPort")} onChange={(port) => change((now) => withProxy(now, { port }))} />
              </div>
              <TextField
                id={at("proxyUser")}
                label={t(takesPassword(proxy.kind) ? "networkProfiles.proxyUser" : "networkProfiles.proxyUserId")}
                value={proxy.user}
                help={t("networkProfiles.optional")}
                wrong={wrongIn("proxyUser")}
                onChange={(user) => change((now) => withProxy(now, { user }))}
              />
              {takesPassword(proxy.kind) && <PasswordFields id={at("proxyPassword")} of={proxy} wrong={wrongIn("proxyPassword")} onChange={(password) => change((now) => withProxy(now, { password }))} />}
            </>
          )}
        </Group>
      )}

      <Group title={t("networkProfiles.hops")}>
        <p className="field-help">{t("networkProfiles.hopsHelp")}</p>
        {wrongIn("hops") !== null && (
          <p className="field-error" role="alert">
            {wrongIn("hops")}
          </p>
        )}
        <ol className="hop-list">
          {hops.map((hop, index) => {
            const number = index + 1;
            const item = t("networkProfiles.hop", { number });
            const remove = t("networkProfiles.removeHop", { number });
            // Nobody gives a program to a team here; one that its file has can be seen, and taken away.
            const hasCommand = index === 0 && proxy === null && !other?.ssm && (!isTeams || edited?.opened.says.hops.some(({ command }) => command !== null));
            return (
              <li key={hop.id} className="hop">
                <div className="hop-header">
                  <span className="hop-title">{item}</span>
                  <MoveButtons item={item} at={index} count={hops.length} onMove={(by) => change((now) => ({ ...now, hops: moved(now.hops, index, by) }))} />
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={remove}
                    title={remove}
                    onClick={() => {
                      // The button goes away with the hop: this one is always there.
                      document.getElementById(at("hops"))?.focus();
                      change((now) => ({ ...now, hops: now.hops.filter(({ id }) => id !== hop.id) }));
                    }}
                  >
                    <Icon name="remove" />
                  </button>
                </div>
                <div className="field-row">
                  <TextField id={at("hopHost", index)} label={t("networkProfiles.host")} value={hop.host} wrong={wrongIn("hopHost", index)} onChange={(host) => setHop(hop, { host })} />
                  <TextField id={at("hopPort", index)} label={t("networkProfiles.port")} value={hop.port} placeholder="22" wrong={wrongIn("hopPort", index)} onChange={(port) => setHop(hop, { port })} />
                </div>
                <TextField id={at("hopUser", index)} label={t("networkProfiles.user")} value={hop.user} wrong={wrongIn("hopUser", index)} onChange={(user) => setHop(hop, { user })} />
                <MethodList steps={hop.auth} first={at("hopAuth", index)} wrong={wrongIn("hopAuth", index)} onChange={(auth) => setHop(hop, { auth })} />
                <div className="field">
                  <span className="field-label">{t("networkProfiles.identityFile")}</span>
                  <FileField
                    label={t("networkProfiles.identityFile")}
                    choose={t("networkProfiles.chooseKey", { number })}
                    value={hop.identityFile}
                    describedBy={`${id}-key-${hop.id}`}
                    onChange={(identityFile) => setHop(hop, { identityFile })}
                    onChoose={() => void chooseKey(hop)}
                  />
                  <p id={`${id}-key-${hop.id}`} className="field-help">
                    {t("networkProfiles.identityFileHelp")}
                  </p>
                </div>
                <PasswordFields id={at("hopPassword", index)} of={hop} wrong={wrongIn("hopPassword", index)} onChange={(password) => setHop(hop, { password })} />
                {hasCommand && <TextField id={`${id}-command`} label={t("networkProfiles.command")} value={hop.command} help={t("networkProfiles.commandHelp")} onChange={(command) => setHop(hop, { command })} />}
              </li>
            );
          })}
        </ol>
        <div className="field-actions">
          <button id={at("hops")} type="button" className="button" data-autofocus={other?.ssm || undefined} onClick={() => change((now) => ({ ...now, hops: [...now.hops, newHop()] }))}>
            <Icon name="add" />
            {t("networkProfiles.addHop")}
          </button>
        </div>
        {notChosen !== null && (
          <p className="field-error" role="alert">
            {notChosen}
          </p>
        )}
      </Group>

      <Group title={t("networkProfiles.network")}>
        <div className="field-row profile-network">
          <TextField id={at("connectTimeout")} label={t("networkProfiles.connectTimeout")} value={form.connectTimeout} placeholder="15" wrong={wrongIn("connectTimeout")} onChange={(connectTimeout) => set({ connectTimeout })} />
          <TextField id={at("keepaliveInterval")} label={t("networkProfiles.keepaliveInterval")} value={form.keepaliveInterval} placeholder="15" wrong={wrongIn("keepaliveInterval")} onChange={(keepaliveInterval) => set({ keepaliveInterval })} />
          <TextField id={at("keepaliveCount")} label={t("networkProfiles.keepaliveCount")} value={form.keepaliveCount} placeholder="3" wrong={wrongIn("keepaliveCount")} onChange={(keepaliveCount) => set({ keepaliveCount })} />
        </div>
        <p className="field-help">{t("networkProfiles.networkHelp")}</p>
      </Group>
    </FormDialog>
  );
}
