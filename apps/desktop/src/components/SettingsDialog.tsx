import { type ChangeEvent, type KeyboardEvent, type ReactNode, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, type FileProblemItem_Serialize as FileProblemItem, type SettingsLimits } from "../bindings";
import { hasFont, widthHere } from "../codeFont";
import { errorText, fileProblemText } from "../errorText";
import { keysNow, keysOf } from "../keymap";
import { rovingTarget } from "../roving";
import { fieldOf, hostsOf, isAtItsControl, SETTINGS_CATEGORIES, type SettingChange, type Settings, type SettingsCategory, wholeNumber } from "../settings";
import type { Offer, UpdateState } from "../updates";
import { AgentsPage } from "./AgentsPage";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { KnownServersPage, RemoveServerDialog, SERVERS_VIEW } from "./KnownServersPage";
import { Segmented } from "./Segmented";
import { ShortcutsPage } from "./ShortcutsPage";
import { UpdateStatus } from "./Updates";

const PORTS = { min: 1, max: 65535 };

const PROXY_HELP = {
  system: "settings.proxySystemHelp",
  own: "settings.proxyOwnHelp",
  none: "settings.proxyNoneHelp",
} as const;

/** Settings: its categories on the left and the chosen one on the right. Each change is saved as
 *  it is made; one the core refuses is said at its control, and what is shown goes back to what
 *  is saved. */
export function SettingsDialog({
  category,
  settings,
  problem,
  update,
  onCategory,
  onCheckUpdate,
  onUpdate,
  onShowCalls,
  onClose,
}: {
  category: SettingsCategory;
  settings: Settings;
  /** The file does not load: the defaults apply, and nothing is saved until it is fixed. */
  problem: FileProblemItem | null;
  update: UpdateState;
  onCategory: (category: SettingsCategory) => void;
  onCheckUpdate: () => void;
  onUpdate: (offer: Offer) => void;
  /** Shows what agents asked for, in the side panel. */
  onShowCalls: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [limits, setLimits] = useState<SettingsLimits | null>(null);
  const [failure, setFailure] = useState<CommandError | null>(null);
  const [servers, setServers] = useState(SERVERS_VIEW);
  useEffect(() => {
    let gone = false;
    void commands.settingsLimits().then((result) => {
      if (gone) return;
      if (result.status === "ok") setLimits(result.data);
      else setFailure(result.error);
    });
    return () => {
      gone = true;
    };
  }, []);

  // The window applies what was saved when it hears it (`settingsChanged`), this dialog too.
  const save = async (change: SettingChange) => {
    const result = await commands.changeSetting(change);
    setFailure(result.status === "ok" ? null : result.error);
  };
  const set = (change: SettingChange) => void save(change);
  const failedField = failure?.kind === "invalidSetting" ? fieldOf(failure.field) : null;
  // What was refused is not said again at a control that has gone back to what is saved.
  const choose = (to: SettingsCategory) => {
    setFailure(null);
    setServers(SERVERS_VIEW);
    onCategory(to);
  };
  const errorOf = (field: keyof Settings) => (failure !== null && failedField === field ? errorText(t, failure) : null);

  const page = (): ReactNode => {
    switch (category) {
      case "appearance":
        return (
          <div className="form">
            <Choice
              id={`${id}-language`}
              label={t("settings.language")}
              value={settings.language}
              options={[
                ["system", t("settings.languageSystem")],
                ["en", t("settings.languageEnglish")],
                ["es", t("settings.languageSpanish")],
              ]}
              onChange={(value) => set({ kind: "language", value })}
            />
            <Field label={t("settings.theme")}>
              <Segmented
                label={t("settings.theme")}
                value={settings.theme}
                options={[
                  ["system", t("settings.themeSystem")],
                  ["light", t("settings.themeLight")],
                  ["dark", t("settings.themeDark")],
                ]}
                onChange={(value) => set({ kind: "theme", value })}
              />
            </Field>
            <Choice
              id={`${id}-size`}
              label={t("settings.interfaceSize")}
              value={String(settings.interfaceSize)}
              options={(limits?.interfaceSizes ?? [settings.interfaceSize]).map((size) => [String(size), t("settings.percent", { size })] as const)}
              onChange={(value) => set({ kind: "interfaceSize", value: Number(value) })}
            />
            <Field label={t("settings.sidebar")}>
              <Segmented
                label={t("settings.sidebar")}
                value={settings.sidebar}
                options={[
                  ["left", t("settings.sidebarLeft")],
                  ["right", t("settings.sidebarRight")],
                ]}
                onChange={(value) => set({ kind: "sidebar", value })}
              />
            </Field>
            <Field label={t("settings.response")}>
              <Segmented
                label={t("settings.response")}
                value={settings.responsePlace}
                options={[
                  ["below", t("settings.responseBelow")],
                  ["beside", t("settings.responseBeside")],
                ]}
                onChange={(value) => set({ kind: "responsePlace", value })}
                describedBy={`${id}-response`}
              />
              <p id={`${id}-response`} className="field-help">
                {t("settings.responseHelp")}
              </p>
            </Field>
          </div>
        );
      case "editor":
        return (
          <div className="form">
            <TypedText
              id={`${id}-font`}
              label={t("settings.editorFont")}
              help={t(settings.editorFont === "" || hasFont(settings.editorFont, widthHere) ? "settings.editorFontHelp" : "settings.editorFontMissing", { font: settings.editorFont })}
              value={settings.editorFont}
              error={errorOf("editorFont")}
              onCommit={(value) => set({ kind: "editorFont", value })}
            />
            <TypedNumber
              id={`${id}-font-size`}
              label={t("settings.editorFontSize")}
              value={settings.editorFontSize}
              range={limits === null ? null : { min: limits.editorFontSizeMin, max: limits.editorFontSizeMax }}
              error={errorOf("editorFontSize")}
              onCommit={(value) => set({ kind: "editorFontSize", value })}
            />
            <Check id={`${id}-numbers`} label={t("settings.editorLineNumbers")} checked={settings.editorLineNumbers} onChange={(value) => set({ kind: "editorLineNumbers", value })} />
            <Check id={`${id}-wrap`} label={t("settings.editorWordWrap")} checked={settings.editorWordWrap} onChange={(value) => set({ kind: "editorWordWrap", value })} />
            <Check id={`${id}-auto-save`} label={t("settings.editorAutoSave")} checked={settings.editorAutoSave} onChange={(value) => set({ kind: "editorAutoSave", value })} />
            <p className="field-help">{t("settings.autoSaveHelp")}</p>
          </div>
        );
      case "history":
        return (
          <div className="form">
            <Check
              id={`${id}-responses`}
              label={t("settings.historyKeepResponses")}
              checked={settings.historyKeepResponses}
              onChange={(value) => set({ kind: "historyKeepResponses", value })}
            />
            <p className="field-help">{t("settings.historyHelp")}</p>
            <Field label={t("settings.historyKeepFor")}>
              <Segmented
                label={t("settings.historyKeepFor")}
                value={settings.historyKeepFor}
                options={[
                  ["week", t("settings.historyWeek")],
                  ["month", t("settings.historyMonth")],
                  ["year", t("settings.historyYear")],
                  ["always", t("settings.historyAlways")],
                ]}
                onChange={(value) => set({ kind: "historyKeepFor", value })}
                describedBy={`${id}-keep-for`}
              />
              <p id={`${id}-keep-for`} className="field-help">
                {t("settings.historyKeepForHelp")}
              </p>
            </Field>
          </div>
        );
      case "proxy":
        return (
          <div className="form">
            <Field label={t("settings.proxyMode")}>
              <Segmented
                label={t("settings.proxyMode")}
                value={settings.proxyMode}
                options={[
                  ["system", t("settings.proxyModeSystem")],
                  ["own", t("settings.proxyModeOwn")],
                  ["none", t("settings.proxyModeNone")],
                ]}
                onChange={(value) => set({ kind: "proxyMode", value })}
                describedBy={`${id}-proxy`}
              />
              <p id={`${id}-proxy`} className="field-help">
                {t(PROXY_HELP[settings.proxyMode])} {t("settings.proxyProfileHelp")}
              </p>
            </Field>
            {settings.proxyMode === "own" && (
              <>
                <Choice
                  id={`${id}-proxy-type`}
                  label={t("settings.proxyType")}
                  value={settings.proxyType}
                  options={[
                    ["http", t("settings.proxyTypeHttp")],
                    ["socks5", t("settings.proxyTypeSocks5")],
                    ["socks4", t("settings.proxyTypeSocks4")],
                  ]}
                  onChange={(value) => set({ kind: "proxyType", value })}
                />
                <TypedText
                  id={`${id}-proxy-host`}
                  label={t("settings.proxyHost")}
                  value={settings.proxyHost}
                  error={errorOf("proxyHost")}
                  onCommit={(value) => set({ kind: "proxyHost", value })}
                />
                <TypedNumber
                  id={`${id}-proxy-port`}
                  label={t("settings.proxyPort")}
                  value={settings.proxyPort}
                  range={PORTS}
                  error={errorOf("proxyPort")}
                  onCommit={(value) => set({ kind: "proxyPort", value })}
                />
                <TypedText
                  id={`${id}-proxy-skip`}
                  label={t("settings.proxySkip")}
                  help={t("settings.proxySkipHelp")}
                  value={settings.proxySkip.join("\n")}
                  lines
                  error={errorOf("proxySkip")}
                  onCommit={(value) => set({ kind: "proxySkip", value: hostsOf(value) })}
                />
              </>
            )}
            {settings.proxyMode !== "none" && (
              <TypedText
                id={`${id}-proxy-user`}
                label={t("settings.proxyUser")}
                help={t("settings.proxyUserHelp")}
                value={settings.proxyUser}
                error={errorOf("proxyUser")}
                onCommit={(value) => set({ kind: "proxyUser", value })}
              />
            )}
          </div>
        );
      case "servers":
        return <KnownServersPage view={servers} onView={(change) => setServers((now) => ({ ...now, ...change }))} />;
      case "agents":
        return <AgentsPage onShowCalls={onShowCalls} />;
      case "shortcuts":
        return <ShortcutsPage settings={settings} onSave={set} />;
      case "updates":
        return (
          <div className="form">
            <UpdateStatus update={update} onCheck={onCheckUpdate} onUpdate={onUpdate} />
            <Check id={`${id}-updates`} label={t("updates.checkOnStart")} checked={settings.updatesCheckOnStart} onChange={(value) => set({ kind: "updatesCheckOnStart", value })} />
            <p className="field-help">{t("updates.help")}</p>
          </div>
        );
      default: {
        const unknown: never = category;
        return unknown;
      }
    }
  };

  if (servers.removing !== null) return <RemoveServerDialog server={servers.removing} onDone={(said) => setServers((now) => ({ ...now, removing: null, said }))} />;
  return (
    <Dialog
      title={t("settings.title")}
      size="lg"
      closeLabel={t("settings.close")}
      onCancel={onClose}
      onKeyDown={(event) => {
        // The keys that close a tab close Settings, whatever they are now.
        const keys = keysOf(event.nativeEvent);
        if (keys !== null && keys === keysNow("close_tab")) {
          event.preventDefault();
          onClose();
        }
      }}
    >
      <div className="settings-body">
        {/* The categories are a vertical tablist with one tab stop: ↑ ↓ Home End choose one, and
            Tab goes on to its first field. */}
        <div
          className="settings-nav"
          role="tablist"
          aria-orientation="vertical"
          aria-label={t("settings.categories")}
          onKeyDown={(event) => {
            const to = rovingTarget(event.key, SETTINGS_CATEGORIES.indexOf(category), SETTINGS_CATEGORIES.length, "vertical");
            const which = to === null ? undefined : SETTINGS_CATEGORIES[to];
            if (which === undefined) return;
            event.preventDefault();
            document.getElementById(`${id}-tab-${which}`)?.focus();
            choose(which);
          }}
        >
          {SETTINGS_CATEGORIES.map((which) => (
            <button
              key={which}
              id={`${id}-tab-${which}`}
              type="button"
              role="tab"
              className="settings-nav-item"
              data-category={which}
              aria-selected={which === category}
              aria-controls={`${id}-panel`}
              tabIndex={which === category ? 0 : -1}
              data-autofocus={which === category ? true : undefined}
              onClick={() => choose(which)}
            >
              {t(`settings.category.${which}`)}
            </button>
          ))}
        </div>
        <section id={`${id}-panel`} className="settings-content" role="tabpanel" aria-labelledby={`${id}-tab-${category}`}>
          <h3 className="settings-heading">{t(`settings.category.${category}`)}</h3>
          {problem !== null && <Banner text={t("settings.fileProblem", { detail: fileProblemText(t, problem) })} />}
          {failure !== null && !isAtItsControl(category, failedField) && <Banner text={t("errors.saveSettings", { detail: errorText(t, failure) })} />}
          {page()}
        </section>
      </div>
    </Dialog>
  );
}

function Banner({ text }: { text: string }) {
  return (
    <p className="settings-banner" role="alert">
      <Icon name="error" />
      <span>{text}</span>
    </p>
  );
}

/** A control that carries its own accessible name, under its visible label. */
function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="field settings-field">
      <span className="field-label" aria-hidden="true">
        {label}
      </span>
      {children}
    </div>
  );
}

/** One of a few values, from a list. */
function Choice<V extends string>({
  id,
  label,
  value,
  options,
  onChange,
}: {
  id: string;
  label: string;
  value: V;
  options: readonly (readonly [V, string])[];
  onChange: (value: V) => void;
}) {
  return (
    <div className="field settings-field">
      <label htmlFor={id}>{label}</label>
      <select
        id={id}
        className="input"
        value={value}
        onChange={(event) => {
          const chosen = options.find(([option]) => option === event.target.value);
          if (chosen) onChange(chosen[0]);
        }}
      >
        {options.map(([option, text]) => (
          <option key={option} value={option}>
            {text}
          </option>
        ))}
      </select>
    </div>
  );
}

/** A setting turned on or off. */
function Check({ id, label, checked, onChange }: { id: string; label: string; checked: boolean; onChange: (value: boolean) => void }) {
  return (
    <div className="check-field">
      <input id={id} type="checkbox" className="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      <label htmlFor={id}>{label}</label>
    </div>
  );
}

/** A typed text, saved when the person leaves the field or, if it is of one line, presses Enter;
 *  Escape puts back what is saved. One that the core refuses stays, to be put right. */
function TypedText({
  id,
  label,
  help,
  value,
  lines = false,
  error,
  onCommit,
}: {
  id: string;
  label: string;
  help?: string;
  value: string;
  /** Whether it has several. */
  lines?: boolean;
  error: string | null;
  onCommit: (value: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    if (draft !== value || error !== null) onCommit(draft);
  };
  const described = [help === undefined ? [] : [`${id}-help`], error === null ? [] : [`${id}-error`]].flat().join(" ");
  const field = {
    id,
    autoComplete: "off",
    spellCheck: false,
    value: draft,
    "aria-invalid": error !== null,
    "aria-describedby": described === "" ? undefined : described,
    onChange: (event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) => setDraft(event.target.value),
    onBlur: commit,
    onKeyDown: (event: KeyboardEvent) => {
      if (event.key === "Enter" && !lines) commit();
      if (event.key === "Escape" && draft !== value) {
        event.preventDefault();
        event.stopPropagation();
        setDraft(value);
      }
    },
  };
  return (
    <div className="field settings-field">
      <label htmlFor={id}>{label}</label>
      {lines ? <textarea className="input input-code" rows={4} {...field} /> : <input className="input" {...field} />}
      {help !== undefined && (
        <p id={`${id}-help`} className="field-help">
          {help}
        </p>
      )}
      {error !== null && (
        <p id={`${id}-error`} className="field-error" role="alert">
          <Icon name="error" />
          <span>{error}</span>
        </p>
      )}
    </div>
  );
}

/** A typed whole number, checked against its range and saved when the person leaves the field or
 *  presses Enter; Escape puts back what is saved. */
function TypedNumber({
  id,
  label,
  value,
  range,
  error,
  onCommit,
}: {
  id: string;
  label: string;
  value: number;
  range: { min: number; max: number } | null;
  error: string | null;
  onCommit: (value: number) => void;
}) {
  const { t } = useTranslation("shell");
  const [draft, setDraft] = useState(String(value));
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => setDraft(String(value)), [value]);
  const commit = () => {
    if (!range || draft.trim() === String(value)) {
      setProblem(null);
      return;
    }
    const checked = wholeNumber(draft, range.min, range.max);
    if ("problem" in checked) {
      setProblem(t("settings.numberRange", { min: checked.problem.min, max: checked.problem.max }));
      return;
    }
    setProblem(null);
    onCommit(checked.value);
  };
  const shown = problem ?? error;
  return (
    <div className="field settings-field settings-number">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className="input input-number"
        inputMode="numeric"
        autoComplete="off"
        value={draft}
        aria-invalid={shown !== null}
        aria-describedby={shown ? `${id}-error` : undefined}
        onChange={(event) => setDraft(event.target.value)}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === "Enter") commit();
          if (event.key === "Escape" && draft !== String(value)) {
            event.preventDefault();
            event.stopPropagation();
            setDraft(String(value));
            setProblem(null);
          }
        }}
      />
      {shown && (
        <p id={`${id}-error`} className="field-error" role="alert">
          <Icon name="error" />
          <span>{shown}</span>
        </p>
      )}
    </div>
  );
}
