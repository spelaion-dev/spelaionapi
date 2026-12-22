import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type CommandError_Serialize as CommandError, events, type FileProblemItem_Serialize as FileProblemItem, type SettingsState_Serialize as SettingsState } from "./bindings";
import { ActivityBar } from "./components/ActivityBar";
import type { EditorPreferences } from "./components/CodeEditor";
import { CommandPalette } from "./components/CommandPalette";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { RequestsPanel } from "./components/RequestsPanel";
import { RequestTab, type TabHandle } from "./components/RequestTab";
import { SettingsDialog } from "./components/SettingsDialog";
import { TabStrip } from "./components/TabStrip";
import { TitleBar } from "./components/TitleBar";
import { WelcomeScreen } from "./components/WelcomeScreen";
import { activated, closed, cycled, type Draft, edited, moved, NO_TABS, opened, type Tabs, unsaved, type Written } from "./drafts";
import { errorText } from "./errorText";
import { applyLanguage } from "./i18n";
import { bindings, type CommandId, commandFor, isRequestCommand, keysOf, needsTab, setKeysInForce } from "./keymap";
import { moveRegion, rememberFocus } from "./regions";
import { followSettings, type Settings, type SettingsCategory } from "./settings";
import { pressed, REQUESTS, type SidePanel, toggled } from "./sidePanel";
import { chooseTheme } from "./theme";

/** The dialog in front, one at a time. */
type Open =
  | { readonly kind: "palette" }
  | { readonly kind: "settings"; readonly category: SettingsCategory }
  /** Closing tabs, or the window, would lose what is written in `lost`. */
  | { readonly kind: "discard"; readonly lost: readonly Draft[]; readonly closing: readonly number[] | "window" };

/** The settings until the file is read, or when there is no folder for it. */
const DEFAULTS: Settings = {
  theme: "system",
  interfaceSize: 100,
  sidebar: "left",
  language: "system",
  editorFontSize: 13,
  editorLineNumbers: true,
  editorWordWrap: false,
  shortcuts: {},
};

export default function App({ initial }: { initial: SettingsState | null }) {
  const { t } = useTranslation("shell");
  const [settings, setSettings] = useState<Settings>(initial?.settings ?? DEFAULTS);
  const [problem, setProblem] = useState<FileProblemItem | null>(initial?.problem ?? null);
  const [panel, setPanel] = useState<SidePanel>(REQUESTS);
  const [tabs, setTabs] = useState<Tabs>(NO_TABS);
  const [dialog, setDialog] = useState<Open | null>(null);
  const [failure, setFailure] = useState<CommandError | null>(null);

  const keys = useMemo(() => bindings(settings.shortcuts), [settings.shortcuts]);
  setKeysInForce(keys);

  const refreshSettings = useRef<() => void>(() => undefined);
  useEffect(() => {
    const following = followSettings(
      (heard) => events.settingsChanged.listen((event) => heard({ settings: event.payload.settings, problem: null })),
      async () => {
        const result = await commands.getSettings();
        return result.status === "ok" ? result.data : null;
      },
      ({ settings: next, problem }) => {
        setSettings(next);
        setProblem(problem);
        chooseTheme(next.theme);
        applyLanguage(next.language);
      },
    );
    refreshSettings.current = () => void following.refresh();
    return following.stop;
  }, []);

  // What last had the focus in each region of the window, to give it back there.
  const regionFocus = useRef(new WeakMap<Element, HTMLElement>());
  useEffect(() => {
    const onFocus = (event: FocusEvent) => rememberFocus(document, event.target, regionFocus.current);
    document.addEventListener("focusin", onFocus);
    return () => document.removeEventListener("focusin", onFocus);
  }, []);

  // A tab that comes to the front takes the focus from the one that left, unless the strip has
  // it: there the arrows go on from tab to tab.
  const inFront = tabs.active;
  useEffect(() => {
    if (inFront === null || document.querySelector("dialog[open]") !== null) return;
    if (document.activeElement?.closest(".tab-strip")) return;
    document.querySelector<HTMLElement>(`#tab-panel-${inFront} .request-address`)?.focus();
  }, [inFront]);

  const handles = useRef(new Map<number, TabHandle>());
  const onHandle = useCallback((id: number, handle: TabHandle | null) => {
    if (handle === null) handles.current.delete(id);
    else handles.current.set(id, handle);
  }, []);
  const handleInFront = () => (tabs.active === null ? undefined : handles.current.get(tabs.active));
  const unavailable = (id: CommandId): string | null => {
    if (needsTab(id) && tabs.active === null) return t("palette.unavailable");
    return isRequestCommand(id) && handleInFront()?.can(id) !== true ? t("palette.notNow") : null;
  };

  const closeWindow = async () => {
    const result = await commands.closeWindow();
    if (result.status === "error") setFailure(result.error);
  };
  const askToClose = (ids: readonly number[] | "window") => {
    const closing = ids === "window" ? tabs.tabs.map((tab) => tab.id) : ids;
    const lost = unsaved(tabs, closing);
    if (lost.length > 0) setDialog({ kind: "discard", lost, closing: ids });
    else if (ids === "window") void closeWindow();
    else setTabs((now) => closed(now, ids));
  };

  const run = (id: CommandId) => {
    if (needsTab(id) && tabs.active === null) return;
    switch (id) {
      case "new_request":
        setTabs(opened);
        return;
      case "send_request":
      case "cancel_request":
      case "save_response":
        handleInFront()?.run(id);
        return;
      case "command_palette":
        setDialog({ kind: "palette" });
        return;
      case "toggle_side_panel":
        setPanel(toggled);
        return;
      case "open_settings":
        // The person may have changed the file by hand.
        refreshSettings.current();
        setDialog({ kind: "settings", category: "appearance" });
        return;
      case "close_tab":
        if (tabs.active !== null) askToClose([tabs.active]);
        return;
      case "next_tab":
        setTabs((now) => cycled(now, 1));
        return;
      case "previous_tab":
        setTabs((now) => cycled(now, -1));
        return;
      case "next_region":
        moveRegion(document, 1, regionFocus.current);
        return;
      case "previous_region":
        moveRegion(document, -1, regionFocus.current);
        return;
      case "full_screen":
        void commands.toggleFullScreen().then((result) => {
          if (result.status === "error") setFailure(result.error);
        });
        return;
      default: {
        const unknown: never = id;
        return unknown;
      }
    }
  };

  // The listeners below live as long as the window and call what the last render made.
  const latest = useRef({ keys, run, askToClose, dialog });
  latest.current = { keys, run, askToClose, dialog };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // The app's keys do not act behind a dialog.
      if (event.defaultPrevented || latest.current.dialog !== null) return;
      const command = commandFor(keysOf(event), latest.current.keys);
      if (command === null) return;
      event.preventDefault();
      // A key that is held down asks once: a request is never sent again by itself.
      if (event.repeat && isRequestCommand(command)) return;
      latest.current.run(command);
    };
    // On the document, not the window: `main.tsx` blocks the reload's keys there, after this.
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, []);
  useEffect(() => {
    // Only once it listens does the window wait for the page to close it.
    const listening = events.windowCloseRequested.listen(() => {
      // The window closes by itself if it does not hear from the page soon.
      void commands.closeRequestHeard();
      latest.current.askToClose("window");
    });
    void listening.then(() => commands.pageClosesWindow(true));
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const active = tabs.tabs.find((tab) => tab.id === tabs.active);
  const title = active ? t("windowTitle", { name: t("tabs.untitled", { number: active.number }) }) : t("appName");
  useEffect(() => {
    void commands.setWindowTitle(title);
  }, [title]);

  const { editorFontSize: fontSize, editorLineNumbers: lineNumbers, editorWordWrap: wordWrap } = settings;
  const preferences = useMemo<EditorPreferences>(() => ({ fontSize, lineNumbers, wordWrap }), [fontSize, lineNumbers, wordWrap]);
  const onWrite = useCallback((id: number, write: (now: Written) => Partial<Written>) => setTabs((now) => edited(now, id, write)), []);

  const front = () => {
    if (dialog === null) return null;
    switch (dialog.kind) {
      case "palette":
        return (
          <CommandPalette
            unavailable={unavailable}
            onCancel={() => setDialog(null)}
            onRun={(id) => {
              setDialog(null);
              // Once the palette has gone and given the focus back: a command may move it.
              requestAnimationFrame(() => latest.current.run(id));
            }}
          />
        );
      case "settings":
        return (
          <SettingsDialog
            category={dialog.category}
            settings={settings}
            problem={problem}
            onCategory={(category) => setDialog({ kind: "settings", category })}
            onClose={() => setDialog(null)}
          />
        );
      case "discard": {
        const { closing, lost } = dialog;
        const several = lost.length > 1;
        return (
          <ConfirmDialog
            title={several ? t("discard.titleSeveral", { count: lost.length }) : t("discard.title")}
            text={several ? t("discard.textSeveral", { count: lost.length }) : t("discard.text", { name: t("tabs.untitled", { number: lost[0]?.number }) })}
            confirm={t("discard.confirm")}
            cancel={t("discard.cancel")}
            onConfirm={() => {
              setDialog(null);
              if (closing === "window") void closeWindow();
              else setTabs((now) => closed(now, closing));
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      default: {
        const unknown: never = dialog;
        return unknown;
      }
    }
  };

  return (
    <div className="app" data-side-panel={panel.kind} data-sidebar-side={settings.sidebar}>
      <TitleBar blocked={dialog !== null} onSearch={() => run("command_palette")} onClose={() => askToClose("window")} />
      {/* What a dialog blocks: everything but the title bar, which moves and closes the window. */}
      <div className="app-regions" inert={dialog !== null}>
        <ActivityBar
          panel={panel}
          settingsOpen={dialog?.kind === "settings"}
          onPress={(view) => setPanel((now) => pressed(now, view))}
          onSettings={() => run("open_settings")}
        />
        {panel.kind === "requests" && <RequestsPanel onNew={() => run("new_request")} onHide={() => run("toggle_side_panel")} />}
        <main className="main">
          <TabStrip
            tabs={tabs}
            onActivate={(id) => setTabs((now) => activated(now, id))}
            onClose={askToClose}
            onMove={(id, to) => setTabs((now) => moved(now, id, to))}
          />
          {failure !== null && (
            <p className="notice" role="alert">
              {t("errors.window", { detail: errorText(t, failure) })}
            </p>
          )}
          <div className="workspace">
            {tabs.tabs.length === 0 && <WelcomeScreen onCommand={run} />}
            {tabs.tabs.map((tab) => (
              <RequestTab key={tab.id} draft={tab} active={tab.id === tabs.active} preferences={preferences} onWrite={onWrite} onHandle={onHandle} />
            ))}
          </div>
        </main>
      </div>
      {front()}
    </div>
  );
}
