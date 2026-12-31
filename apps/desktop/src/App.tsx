import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { useTranslation } from "react-i18next";
import { type ChangedItem_Serialize as ChangedItem, commands, type CommandError_Serialize as CommandError, type EnvironmentItem_Serialize as EnvironmentItem, type EnvironmentSaysItem_Serialize as EnvironmentSaysItem, events, type ExampleItem_Serialize as ExampleItem, type FileProblemItem_Serialize as FileProblemItem, type RestoredItem_Serialize as RestoredItem, type ReviewItem_Serialize as ReviewItem, type SecretsToCopyItem, type SettingsState_Serialize as SettingsState, type ShellItem, type TargetItem, type TreeItemItem, type ValueItem } from "./bindings";
import { type AnswerPlace, USUAL_SIZE } from "./answerPlace";
import { ActivityBar } from "./components/ActivityBar";
import { AgentsPanel } from "./components/AgentsPanel";
import type { EditorPreferences } from "./components/CodeEditor";
import { CommandPalette, type PaletteMode } from "./components/CommandPalette";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { CookiesDialog } from "./components/CookiesDialog";
import { CookiesNotice } from "./components/CookiesNotice";
import { CopyCodeDialog, CopyCurlDialog, PasteCurlDialog } from "./components/CurlDialogs";
import { CopyK6Dialog } from "./components/CopyK6Dialog";
import { DuplicateEnvironmentDialog } from "./components/DuplicateEnvironmentDialog";
import { EnvironmentColumns } from "./components/EnvironmentColumns";
import { EnvironmentDialog } from "./components/EnvironmentDialog";
import type { EnvironmentActions } from "./components/EnvironmentPicker";
import { ExampleDialog } from "./components/ExampleDialog";
import { OpenFolderDialog, ReviewDialog } from "./components/FolderDialogs";
import { HistoryPanel } from "./components/HistoryPanel";
import { MakeVariableDialog } from "./components/MakeVariableDialog";
import { NetworkProfilesDialog } from "./components/NetworkProfilesDialog";
import { PostmanDialog } from "./components/PostmanDialog";
import { MoveDialog, NameDialog, SaveDialog } from "./components/RequestDialogs";
import { RequestsPanel } from "./components/RequestsPanel";
import type { AnswerLayout } from "./components/AnswerSplit";
import { RequestTab, type TabHandle } from "./components/RequestTab";
import type { TreeActions } from "./components/RequestTree";
import { SendAskDialog } from "./components/SendDialogs";
import { SettingsDialog } from "./components/SettingsDialog";
import { TabStrip } from "./components/TabStrip";
import { TitleBar } from "./components/TitleBar";
import { UpdateDialog, UpdateNotice } from "./components/Updates";
import { VariablesProvider, type VariablesHandle } from "./components/Variables";
import { WelcomeScreen } from "./components/WelcomeScreen";
import { activated, changeOf, cycled, type Draft, draftItem, duplicated, edited, editedItem, moved, NO_TABS, noticeClosed, opened, openedAgain, openTabItems, pasted, pinned, restored, unsaved, type Written } from "./drafts";
import { asWritten, savedOf, tunnelsOf, typesOf } from "./environments";
import { canCompare, missingIn } from "./environmentView";
import { errorText, historyProblemText, namesInText } from "./errorText";
import { applyLanguage } from "./i18n";
import { bindings, type CommandId, commandFor, isInFolder, isRequestCommand, isTeamCommand, isTreeCommand, isVariableCommand, keysOf, needsTab, setKeysInForce, tabNumber, type TeamCommand, type TreeCommand } from "./keymap";
import { keepFocus } from "./keptFocus";
import { moveRegion, rememberFocus } from "./regions";
import { followSettings, type SettingChange, type Settings, type SettingsCategory } from "./settings";
import { AGENTS, HISTORY, pressed, REQUESTS, type SidePanel, toggled } from "./sidePanel";
import type { Ask } from "./sends";
import { suggestedName, tabName } from "./tabNames";
import { chooseTheme } from "./theme";
import { chosenIn, folderSelected, isOrdered, isTeam, keyOf, requestsIn, revealed, spotNext, teamOf } from "./tree";
import { type Offer, offered, type UpdateState } from "./updates";
import { useAutoSave } from "./useAutoSave";
import { useClosedTabs } from "./useClosedTabs";
import { useEnvironments } from "./useEnvironments";
import { markUsed } from "./useFinder";
import { useHistory } from "./useHistory";
import { type Forgotten, useKeeping } from "./useKeeping";
import { useRequests } from "./useRequests";
import { useTabs } from "./useTabs";
import { useVariables } from "./useVariables";
import type { Selected } from "./variableTarget";

/** What closing was asked for: some tabs, or the window. */
type Closing = readonly number[] | "window";
/** What goes on once a tab is saved: closing what was to be closed, or saving the tabs `ids`,
 *  which have to be asked about. */
type Next = { readonly kind: "close"; readonly closing: Closing } | { readonly kind: "save"; readonly ids: readonly number[] };

/** The dialog in front, one at a time. */
type Open =
  | { readonly kind: "palette"; readonly mode: PaletteMode }
  | { readonly kind: "settings"; readonly category: SettingsCategory }
  /** `keeps`: whether the open tabs come back after it. `warnings`: what would be lost, in words. */
  | { readonly kind: "update"; readonly offer: Offer; readonly keeps: boolean; readonly warnings: readonly string[] }
  /** Closing tabs, or the window, would lose what is written in `lost`. A tab can be opened again
   *  without what may be secret, which is called `names`. */
  | { readonly kind: "discard"; readonly lost: readonly Draft[]; readonly names: readonly string[]; readonly closing: Closing }
  /** Where a new request is saved. */
  | { readonly kind: "save"; readonly tab: Draft; readonly next: Next | null }
  /** The file of the tab's request is not what the tab read. */
  | { readonly kind: "overwrite"; readonly tab: Draft; readonly next: Next | null }
  /** Closing the window would forget what may be secret in `lost`; the rest is kept. */
  | { readonly kind: "forget"; readonly lost: readonly Forgotten[] }
  /** A cURL command to be read; `text` is one that could not be, pasted in tab `into`. */
  | { readonly kind: "pasteCurl"; readonly text: string; readonly into: number | null }
  | { readonly kind: "copyCurl" | "copyCode"; readonly tab: Draft }
  | { readonly kind: "importPostman" }
  | { readonly kind: "clearHistory" }
  /** In the team's folder `inside`, or with `null` one of the person's. */
  | { readonly kind: "newEnvironment"; readonly inside: string | null }
  | { readonly kind: "openFolder" }
  /** Of a team's folder; `tab` is the one whose send was refused for it. */
  | { readonly kind: "review"; readonly review: ReviewItem; readonly tab: number | null }
  | { readonly kind: "stopTrusting" | "closeFolder"; readonly team: string; readonly name: string }
  | { readonly kind: "copyK6"; readonly folder: string; readonly name: string; readonly environment: EnvironmentItem | null }
  /** Of the environment `id`, or of what is sent in none. */
  | { readonly kind: "cookies"; readonly id: string | null; readonly name: string | null }
  /** The answer of the send `send`, to be an example of its request. */
  | { readonly kind: "example"; readonly request: string; readonly send: number }
  | { readonly kind: "deleteExample"; readonly request: string; readonly own: string; readonly name: string }
  /** `says`: what its file said when the dialog opened. `missing`: the variables whose secret the
   *  keychain does not have. */
  | { readonly kind: "environment"; readonly id: string; readonly says: EnvironmentSaysItem; readonly missing: readonly string[] }
  /** `secrets`: the variables whose secret a copy could take with it. */
  | { readonly kind: "duplicateEnvironment"; readonly id: string; readonly name: string; readonly secrets: SecretsToCopyItem }
  | { readonly kind: "compareEnvironments" }
  | { readonly kind: "networkProfiles" }
  /** A text of a request, to be a variable of the environment `id`. */
  | { readonly kind: "makeVariable"; readonly selected: Selected; readonly environment: EnvironmentItem }
  | { readonly kind: "deleteEnvironment"; readonly id: string; readonly name: string }
  /** A new folder, or a collection when it is inside none. */
  | { readonly kind: "folder"; readonly inside: string | null }
  /** Back to the alphabetical order, of a folder; with `null`, of the collections. */
  | { readonly kind: "sort"; readonly inside: string | null; readonly name: string | null }
  | { readonly kind: "rename"; readonly item: TreeItemItem; readonly name: string }
  /** What is chosen in the tree: never none. */
  | { readonly kind: "move" | "delete"; readonly items: readonly TreeItemItem[] };

const NO_CHANGES: readonly ChangedItem[] = [];
const NO_ENVIRONMENTS: readonly EnvironmentItem[] = [];

/** The settings until the file is read, or when there is no folder for it. */
const DEFAULTS: Settings = {
  theme: "system",
  interfaceSize: 100,
  sidebar: "left",
  language: "system",
  editorFontSize: 13,
  editorLineNumbers: true,
  editorWordWrap: false,
  editorAutoSave: false,
  historyKeepResponses: true,
  historyKeepFor: "always",
  responsePlace: "below",
  responseSizeBelow: USUAL_SIZE,
  responseSizeBeside: USUAL_SIZE,
  proxyMode: "system",
  proxyType: "http",
  proxyHost: "",
  proxyPort: 8080,
  proxySkip: [],
  proxyUser: "",
  updatesCheckOnStart: true,
  shortcuts: {},
};

/** The tabs that were open. They are kept from then on, unless they could not be read or, with
 *  `null`, another SpelaionAPI that is running keeps its own. */
export type OpenTabs = { readonly status: "ok"; readonly data: readonly RestoredItem[] | null } | { readonly status: "error"; readonly error: CommandError };

export default function App({ initial, open }: { initial: SettingsState | null; open: OpenTabs }) {
  const { t } = useTranslation("shell");
  const [settings, setSettings] = useState<Settings>(initial?.settings ?? DEFAULTS);
  const [problem, setProblem] = useState<FileProblemItem | null>(initial?.problem ?? null);
  const [panel, setPanel] = useState<SidePanel>(REQUESTS);
  const tabsState = useTabs(() => (open.status === "ok" && open.data !== null ? restored(open.data) : NO_TABS));
  const { tabs, change: setTabs } = tabsState;
  const requests = useRequests(tabsState);
  const changed = requests.tree?.changed ?? NO_CHANGES;
  const keepNow = useKeeping(tabsState, changed, open.status === "ok" && open.data !== null);
  const closedTabs = useClosedTabs(tabsState, changed);
  useAutoSave(tabsState, changed, settings.editorAutoSave, requests.saveOnItsOwn);
  const history = useHistory(panel.kind === "history", settings.historyKeepFor);
  /** How many times its command was run: each one takes the focus to it. */
  const [historyAsked, setHistoryAsked] = useState(0);
  const [agentsAsked, setAgentsAsked] = useState(0);
  const [dialog, setDialog] = useState<Open | null>(null);
  /** What something that ends later goes by: the person may have closed the one that asked for it. */
  const dialogNow = useRef(dialog);
  dialogNow.current = dialog;
  /** What the sends of the tabs ask, each after the one before. */
  const [asks, setAsks] = useState<readonly { readonly tab: number; readonly ask: Ask }[]>([]);
  const onAsk = useCallback((tab: number, ask: Ask | null) => {
    setAsks((now) => [...now.filter((one) => one.tab !== tab), ...(ask === null ? [] : [{ tab, ask }])]);
  }, []);
  const blocked = dialog !== null || asks.length > 0;
  const { environments, problem: environmentsProblem, refresh: refreshEnvironments, choose: chooseEnvironment } = useEnvironments();
  const variables = useVariables(environments);
  /** The field where variables are written that had the focus last. */
  const inField = useRef<VariablesHandle>(null);
  /** What could not be done with an environment, in words. */
  const [notDone, setNotDone] = useState<string | null>(null);
  const [failure, setFailure] = useState<CommandError | null>(null);
  const [update, setUpdate] = useState<UpdateState>({ kind: "unknown" });
  /** The version whose notice was put off. */
  const [putOff, setPutOff] = useState<string | null>(null);

  const keys = useMemo(() => bindings(settings.shortcuts), [settings.shortcuts]);
  setKeysInForce(keys);

  // The second frame begins once the first one is on the screen.
  useEffect(() => {
    requestAnimationFrame(() => requestAnimationFrame(() => void commands.pageReady()));
  }, []);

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

  useEffect(() => keepFocus(document), []);

  // A tab that comes to the front takes the focus from the one that left, unless the strip or
  // the tree has it: there the arrows go on from one to the next.
  const inFront = tabs.active;
  const focusTab = useCallback((id: number) => document.querySelector<HTMLElement>(`#tab-panel-${id} .request-address`)?.focus(), []);
  useEffect(() => {
    if (inFront === null || document.querySelector("dialog[open]") !== null) return;
    if (document.activeElement?.closest(".tab-strip, .request-tree")) return;
    focusTab(inFront);
  }, [inFront, focusTab]);
  // The requests that were in front last are found before the others.
  const placeInFront = tabs.tabs.find((tab) => tab.id === inFront)?.place;
  const requestInFront = placeInFront?.kind === "saved" ? placeInFront.request : null;
  useEffect(() => {
    if (requestInFront !== null) markUsed({ kind: "request", id: requestInFront });
  }, [requestInFront]);
  /** Whether the tab in front takes the focus once it is drawn, wherever it is. */
  const focusNext = useRef(false);
  useEffect(() => {
    if (!focusNext.current || inFront === null) return;
    focusNext.current = false;
    focusTab(inFront);
  });

  const handles = useRef(new Map<number, TabHandle>());
  const onHandle = useCallback((id: number, handle: TabHandle | null) => {
    if (handle === null) handles.current.delete(id);
    else handles.current.set(id, handle);
  }, []);
  const handleInFront = () => (tabs.active === null ? undefined : handles.current.get(tabs.active));
  /** The environment that is chosen, when it can be edited or deleted. */
  const chosenEnvironment = environments?.chosen.kind === "one" ? environments.chosen.environment : null;
  const editEnvironment = async (id: string) => {
    setNotDone(null);
    // The keychain can take its time, or ask to be unlocked: what is not known of its secrets does
    // not keep it from being edited.
    const beside = commands.environmentsSideBySide([id]);
    const result = await commands.openEnvironment(id);
    void refreshEnvironments();
    if (result.status === "error") {
      setNotDone(errorText(t, result.error));
      return;
    }
    const says = result.data;
    setDialog({ kind: "environment", id, says, missing: [] });
    const columns = await beside;
    if (columns.status === "ok") setDialog((now) => (now?.kind === "environment" && now.says === says ? { ...now, missing: missingIn(says, columns.data[0]) } : now));
  };
  const edit = useRef(editEnvironment);
  edit.current = editEnvironment;
  const duplicateEnvironment = async (id: string) => {
    setNotDone(null);
    const name = environments?.state.environments.find((one) => one.id === id)?.name ?? id;
    const result = await commands.secretsToCopy(id);
    if (result.status === "ok") setDialog({ kind: "duplicateEnvironment", id, name, secrets: result.data });
    else setNotDone(errorText(t, result.error));
  };
  const duplicateOne = useRef(duplicateEnvironment);
  duplicateOne.current = duplicateEnvironment;
  const showCookies = () => {
    if (environments !== null && environments.chosen.kind !== "gone") setDialog({ kind: "cookies", id: chosenEnvironment?.id ?? null, name: chosenEnvironment?.name ?? null });
  };
  const cookies = useRef(showCookies);
  cookies.current = showCookies;
  const environmentActions = useMemo<EnvironmentActions>(
    () => ({
      choose: (id) => {
        void chooseEnvironment(id);
        if (id !== null) markUsed({ kind: "environment", id });
      },
      create: () => setDialog({ kind: "newEnvironment", inside: null }),
      edit: (id) => void edit.current(id),
      duplicate: (id) => void duplicateOne.current(id),
      compare: () => setDialog({ kind: "compareEnvironments" }),
      cookies: () => cookies.current(),
      networkProfiles: () => setDialog({ kind: "networkProfiles" }),
    }),
    [chooseEnvironment],
  );

  const allTabs = tabs.tabs.map((tab) => tab.id);
  /** Where what is selected in the tree would go, one up or one down. */
  const spotOf = (id: "move_item_up" | "move_item_down") =>
    requests.tree === null ? null : spotNext(requests.tree, items, id === "move_item_up" ? -1 : 1);
  const hasOrder = (inside: string | null) => requests.tree !== null && isOrdered(requests.tree, inside);
  const unavailable = (id: CommandId): string | null => {
    if ((id === "edit_environment" || id === "duplicate_environment") && (chosenEnvironment === null || chosenEnvironment.problem !== null)) return t("palette.noEnvironment");
    if (id === "delete_environment" && chosenEnvironment === null) return t("palette.noEnvironment");
    if (id === "compare_environments" && (environments === null || !canCompare(environments.state))) return t("palette.noTwoEnvironments");
    if (id === "show_cookies" && (environments === null || environments.chosen.kind === "gone")) return t("palette.noEnvironment");
    if (needsTab(id) && tabs.active === null) return t("palette.unavailable");
    if ((tabNumber(id) ?? 0) >= tabs.tabs.length && tabNumber(id) !== null) return t("palette.notNow");
    if (id === "show_request_history" && requestInFront === null) return t("palette.notSaved");
    if (id === "reopen_tab" && !closedTabs.canReopen) return t("palette.notNow");
    if (id === "save_all" && unsaved(tabs, allTabs, changed).length === 0) return t("palette.notNow");
    if (isTreeCommand(id) && selected === null) return t("palette.unselected");
    if (isTreeCommand(id) && !isInFolder(id) && items.length === 0) return t("palette.notNow");
    if (id === "rename_item" && items.length > 1) return t("palette.onlyOne");
    if ((id === "move_item_up" || id === "move_item_down") && spotOf(id) === null) return t("palette.notNow");
    if (id === "sort_folder" && !hasOrder(folderSelected(requests.view))) return t("palette.notNow");
    if (id === "sort_collections" && !hasOrder(null)) return t("palette.notNow");
    if (isTeamCommand(id) && teamSelected === null) return t("palette.noTeam");
    if (isVariableCommand(id) && inField.current?.can(id) !== true) return t(`palette.not.${id}`);
    if (id === "filter_requests" && (requests.tree?.count ?? 0) === 0) return t("palette.notNow");
    return isRequestCommand(id) && handleInFront()?.can(id) !== true ? t("palette.notNow") : null;
  };

  const closeWindow = async () => {
    const result = await commands.closeWindow();
    if (result.status === "error") setFailure(result.error);
  };
  const close = async (closing: Closing) => {
    if (closing === "window") await closeWindow();
    else await closedTabs.close(closing);
  };
  /** Asks about what would be lost: of the window, only what is not kept for the next time. */
  const askToClose = async (closing: Closing) => {
    if (closing === "window") {
      const lost = await keepNow();
      if (lost !== null) {
        if (lost.length > 0) setDialog({ kind: "forget", lost });
        else await closeWindow();
        return;
      }
    }
    const lost = unsaved(tabs, closing === "window" ? allTabs : closing, changed);
    if (lost.length === 0) {
      void close(closing);
      return;
    }
    const secrets = closing === "window" ? null : await commands.onlyInTabs(openTabItems({ ...tabs, tabs: lost }, changed));
    const names = secrets?.status === "ok" ? [...new Set(secrets.data.flat())] : [];
    setDialog({ kind: "discard", lost, names, closing });
  };
  const forgotten = (lost: readonly Forgotten[]) => lost.map(({ tab, names }) => t("forget.of", { name: tabName(t, tab), names: names.join(", ") })).join("; ");
  const checkForUpdate = async () => {
    setUpdate({ kind: "checking" });
    const result = await commands.checkForUpdate();
    setUpdate(result.status === "ok" ? { kind: "checked", found: result.data } : { kind: "failed", text: errorText(t, result.error) });
  };
  /** Asks whether to install an update, with what would be lost: it starts the app again. */
  const askToUpdate = async (offer: Offer) => {
    const lost = await keepNow();
    const notSaved = lost === null ? unsaved(tabs, allTabs, changed) : [];
    const warnings = [
      ...([...handles.current.values()].some((tab) => tab.can("cancel_request")) ? [t("updates.sending")] : []),
      ...(notSaved.length > 0 ? [t("updates.notKept", { what: notSaved.map((tab) => tabName(t, tab)).join(", ") })] : []),
      ...(lost !== null && lost.length > 0 ? [t("updates.forgets", { what: forgotten(lost) })] : []),
    ];
    setDialog({ kind: "update", offer, keeps: lost !== null, warnings });
  };
  /** Saves a tab, asking what it needs to, and then goes on with what was next. */
  const save = async (tab: Draft, next: Next | null, over = false) => {
    if (tab.place.kind === "new") {
      setDialog({ kind: "save", tab, next });
      return;
    }
    const outcome = await requests.save(tab.id, over);
    if (outcome === "changed") setDialog({ kind: "overwrite", tab, next });
    else if (outcome === "saved") goOn(next);
  };
  /** Of the tabs to be saved, asks about the first one that is still there. */
  const goOn = (next: Next | null) => {
    if (next === null) return;
    if (next.kind === "close") {
      void close(next.closing);
      return;
    }
    const [tab] = unsaved(tabsState.now(), next.ids, changed);
    if (tab === undefined) return;
    setTabs((now) => activated(now, tab.id));
    void save(tab, { kind: "save", ids: next.ids.filter((id) => id !== tab.id) });
  };
  /** Saves every tab that has something else than its file. First those that need no question. */
  const saveAll = async () => {
    const ask: number[] = [];
    for (const { id, place } of unsaved(tabs, allTabs, changed)) {
      if (place.kind === "new" || (await requests.save(id, false)) === "changed") ask.push(id);
    }
    goOn({ kind: "save", ids: ask });
  };

  // What the commands of the tree act on: what is selected there, while it is there.
  const { selected: chosen } = requests.view;
  const selected = chosen === null ? null : (requests.tree?.nodes.get(keyOf(chosen)) ?? null);
  const items = requests.tree === null ? [] : chosenIn(requests.tree, requests.view);
  const teamSelected = selected === null ? null : teamOf(selected.id);
  const nameOf = (item: TreeItemItem) => requests.tree?.nodes.get(keyOf(item))?.name ?? item.id;
  const actions: TreeActions = {
    open: (request, focus) =>
      void requests.open(request).then((opened) => {
        if (!opened || !focus) return;
        focusNext.current = true;
        setTabs((now) => ({ ...now }));
      }),
    newRequest: (folder) => {
      focusNext.current = true;
      setTabs((now) => opened(now, folder));
    },
    newFolder: (inside) => setDialog({ kind: "folder", inside }),
    rename: (item) => setDialog({ kind: "rename", item, name: nameOf(item) }),
    duplicate: (all) => void requests.duplicate(all),
    move: (all) => setDialog({ kind: "move", items: all }),
    moveTo: (all, inside) => void requests.moveTo(all, inside),
    place: (all, spot) => void requests.place(all, spot),
    sort: (inside) => setDialog({ kind: "sort", inside, name: inside === null ? null : nameOf({ kind: "folder", id: inside }) }),
    remove: (all) => setDialog({ kind: "delete", items: all }),
    copyK6: (folder) => {
      // Nothing goes in one that is not there, and never in another or in none.
      if (environments !== null && environments.chosen.kind !== "gone") setDialog({ kind: "copyK6", folder, name: nameOf({ kind: "folder", id: folder }), environment: chosenEnvironment });
    },
    openFolder: () => setDialog({ kind: "openFolder" }),
    review: (team) => void reviewFolder(team),
    stopTrusting: (team) => setDialog({ kind: "stopTrusting", team, name: nameOf({ kind: "folder", id: team }) }),
    closeFolder: (team) => setDialog({ kind: "closeFolder", team, name: nameOf({ kind: "folder", id: team }) }),
    newEnvironment: (inside) => setDialog({ kind: "newEnvironment", inside }),
  };

  /** Shows what is not as it was trusted in the team's folder `team`. */
  const reviewFolder = async (team: string) => {
    const result = await commands.reviewFolder(team);
    if (result.status === "error") setFailure(result.error);
    else setDialog({ kind: "review", review: result.data, tab: null });
  };
  /** Opens the team's folder of a repository, and shows its review unless it is all trusted. */
  const openFolder = async (path: string): Promise<string | null> => {
    const result = await commands.openFolder(path);
    if (result.status === "error") return errorText(t, result.error);
    setDialog(null);
    await Promise.all([requests.showFolder(result.data), refreshEnvironments()]);
    const review = await commands.reviewFolder(result.data);
    if (review.status === "error") setFailure(review.error);
    else if (!review.data.isAsTrusted) setDialog({ kind: "review", review: review.data, tab: null });
    return null;
  };

  /** Opens what was found, and shows where it is in the tree. */
  const goTo = (target: TargetItem) => {
    switch (target.kind) {
      case "request":
        requests.setView((view) => revealed(view, { kind: "request", id: target.id }));
        actions.open(target.id, true);
        return;
      case "folder":
        flushSync(() => {
          setPanel(REQUESTS);
          requests.setView((view) => {
            const next = revealed(view, { kind: "folder", id: target.id });
            return { ...next, open: new Set([...next.open, target.id]) };
          });
        });
        document.querySelector<HTMLElement>(".request-tree")?.focus();
        markUsed(target);
        return;
      case "environment":
        environmentActions.edit(target.id);
        markUsed(target);
        return;
      default: {
        const unknown: never = target;
        return unknown;
      }
    }
  };

  /** Shows in the history what the saved request of a tab sent, and nothing else. */
  const showSent = (id: number) => {
    const tab = tabs.tabs.find((one) => one.id === id);
    if (tab?.place.kind !== "saved") return;
    const request = { id: tab.place.request, name: tabName(t, tab) };
    flushSync(() => {
      history.showOnly(request);
      setPanel(HISTORY);
      setHistoryAsked((times) => times + 1);
    });
  };
  /** Shows a send of the history in a tab of its own. Nothing is sent. */
  const openPast = async (id: number) => {
    const result = await commands.openPast(id);
    if (result.status === "error") setFailure(result.error);
    else if (result.data !== null) {
      const past = result.data;
      focusNext.current = true;
      setTabs((now) => openedAgain(now, past, (folder) => requests.tree?.folders.some((one) => one.id === folder) ?? false));
    }
  };

  /** Shows what a cURL command asks for in a tab. Says why it cannot, in words. */
  const pasteCurl = async (text: string, shell: ShellItem | null, into: number | null): Promise<string | null> => {
    const result = await commands.readCurl(text, shell);
    if (result.status === "error") return errorText(t, result.error);
    setTabs((now) => pasted(now, result.data, into));
    return null;
  };
  const copyAs = (kind: "copyCurl" | "copyCode", id: number) => {
    const tab = tabs.tabs.find((one) => one.id === id);
    if (tab !== undefined) setDialog({ kind, tab });
  };

  const runInTeam = (id: TeamCommand, team: string) => {
    switch (id) {
      case "review_folder":
        return actions.review(team);
      case "stop_trusting":
        return actions.stopTrusting(team);
      case "close_folder":
        return actions.closeFolder(team);
      default: {
        const unknown: never = id;
        return unknown;
      }
    }
  };
  const runInTree = (id: TreeCommand) => {
    const [item] = items;
    if (item === undefined && !isInFolder(id)) return;
    switch (id) {
      case "new_folder":
        return actions.newFolder(folderSelected(requests.view));
      case "rename_item":
        return item === undefined || items.length > 1 ? undefined : actions.rename(item);
      case "duplicate_item":
        return actions.duplicate(items);
      case "move_item":
        return actions.move(items);
      case "move_item_up":
      case "move_item_down": {
        const spot = spotOf(id);
        return spot === null ? undefined : actions.place(items, spot);
      }
      case "sort_folder": {
        const inside = folderSelected(requests.view);
        return hasOrder(inside) ? actions.sort(inside) : undefined;
      }
      case "delete_item":
        return actions.remove(items);
      default: {
        const unknown: never = id;
        return unknown;
      }
    }
  };
  /** Changes a setting from outside the settings, which say what is wrong with their file. */
  const changeSetting = async (change: SettingChange, category: SettingsCategory) => {
    const result = await commands.changeSetting(change);
    if (result.status === "error") setDialog({ kind: "settings", category });
  };
  const duplicateTab = (id: number) => setTabs((now) => duplicated(now, id));
  const pinTab = (id: number) => setTabs((now) => pinned(now, id, now.tabs.some((tab) => tab.id === id && !tab.pinned)));
  const run = (id: CommandId) => {
    if (needsTab(id) && tabs.active === null) return;
    switch (id) {
      case "new_request":
        focusNext.current = true;
        setTabs((now) => opened(now));
        return;
      case "save_request": {
        const tab = tabs.tabs.find((one) => one.id === tabs.active);
        if (tab !== undefined) void save(tab, null);
        return;
      }
      case "save_all":
        void saveAll();
        return;
      case "toggle_auto_save":
        void changeSetting({ kind: "editorAutoSave", value: !settings.editorAutoSave }, "editor");
        return;
      case "move_response":
        void changeSetting({ kind: "responsePlace", value: settings.responsePlace === "below" ? "beside" : "below" }, "appearance");
        return;
      case "reopen_tab":
        void closedTabs.reopen();
        return;
      case "duplicate_tab":
        if (tabs.active !== null) duplicateTab(tabs.active);
        return;
      case "pin_tab":
        if (tabs.active !== null) pinTab(tabs.active);
        return;
      case "move_tab_right":
      case "move_tab_left": {
        const { active } = tabs;
        const step = id === "move_tab_right" ? 1 : -1;
        if (active !== null) setTabs((now) => moved(now, active, now.tabs.findIndex((tab) => tab.id === active) + step));
        return;
      }
      case "go_to_tab_1":
      case "go_to_tab_2":
      case "go_to_tab_3":
      case "go_to_tab_4":
      case "go_to_tab_5":
      case "go_to_tab_6":
      case "go_to_tab_7":
      case "go_to_tab_8":
      case "last_tab": {
        const tab = tabs.tabs.at(tabNumber(id) ?? -1);
        if (tab !== undefined) setTabs((now) => activated(now, tab.id));
        return;
      }
      case "paste_curl":
        setDialog({ kind: "pasteCurl", text: "", into: tabs.active });
        return;
      case "copy_as_curl":
        if (tabs.active !== null) copyAs("copyCurl", tabs.active);
        return;
      case "copy_as_code":
        if (tabs.active !== null) copyAs("copyCode", tabs.active);
        return;
      case "import_postman":
        setDialog({ kind: "importPostman" });
        return;
      case "new_environment":
        environmentActions.create();
        return;
      case "edit_environment":
        if (chosenEnvironment !== null) environmentActions.edit(chosenEnvironment.id);
        return;
      case "duplicate_environment":
        if (chosenEnvironment !== null) environmentActions.duplicate(chosenEnvironment.id);
        return;
      case "compare_environments":
        environmentActions.compare();
        return;
      case "delete_environment":
        if (chosenEnvironment !== null) setDialog({ kind: "deleteEnvironment", id: chosenEnvironment.id, name: chosenEnvironment.name });
        return;
      case "show_cookies":
        environmentActions.cookies();
        return;
      case "network_profiles":
        environmentActions.networkProfiles();
        return;
      case "filter_requests":
        // The panel is there before this ends: what is typed next goes to the filter.
        flushSync(() => setPanel(REQUESTS));
        document.querySelector<HTMLInputElement>(".tree-filter-field")?.select();
        return;
      case "new_collection":
        actions.newFolder(null);
        return;
      case "new_folder":
      case "rename_item":
      case "duplicate_item":
      case "move_item":
      case "move_item_up":
      case "move_item_down":
      case "delete_item":
      case "sort_folder":
        if (selected !== null) runInTree(id);
        return;
      case "sort_collections":
        if (hasOrder(null)) actions.sort(null);
        return;
      case "open_folder":
        actions.openFolder();
        return;
      case "review_folder":
      case "stop_trusting":
      case "close_folder":
        if (teamSelected !== null) runInTeam(id, teamSelected);
        return;
      case "send_request":
      case "cancel_request":
      case "save_response":
      case "save_example":
      case "format_body":
      case "only_request":
      case "only_response":
      case "older_response":
      case "newer_response":
      case "choose_environment":
        handleInFront()?.run(id);
        return;
      case "show_variable":
      case "make_variable":
        inField.current?.run(id);
        return;
      case "show_history":
        flushSync(() => {
          setPanel(HISTORY);
          setHistoryAsked((times) => times + 1);
        });
        return;
      case "show_agents":
        flushSync(() => {
          setPanel(AGENTS);
          setAgentsAsked((times) => times + 1);
        });
        return;
      case "show_request_history":
        if (tabs.active !== null) showSent(tabs.active);
        return;
      case "clear_history":
        setDialog({ kind: "clearHistory" });
        return;
      case "command_palette":
        setDialog({ kind: "palette", mode: "commands" });
        return;
      case "go_to":
        setDialog({ kind: "palette", mode: "names" });
        return;
      case "search_inside":
        setDialog({ kind: "palette", mode: "inside" });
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
        if (tabs.active !== null) void askToClose([tabs.active]);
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
  const latest = useRef({ keys, run, goTo, askToClose, blocked, checkForUpdate });
  latest.current = { keys, run, goTo, askToClose, blocked, checkForUpdate };
  // Once, as the app starts, when the settings say so. What fails is said in Settings only.
  const checksOnStart = useRef(settings.updatesCheckOnStart);
  useEffect(() => {
    if (checksOnStart.current) void latest.current.checkForUpdate();
    checksOnStart.current = false;
  }, []);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // The app's keys do not act behind a dialog.
      if (event.defaultPrevented || latest.current.blocked) return;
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
      void latest.current.askToClose("window");
    });
    void listening.then(() => commands.pageClosesWindow(true));
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const active = tabs.tabs.find((tab) => tab.id === tabs.active);
  const title = active ? t("windowTitle", { name: tabName(t, active) }) : t("appName");
  useEffect(() => {
    void commands.setWindowTitle(title);
  }, [title]);

  const { editorFontSize: fontSize, editorLineNumbers: lineNumbers, editorWordWrap: wordWrap } = settings;
  const preferences = useMemo<EditorPreferences>(() => ({ fontSize, lineNumbers, wordWrap }), [fontSize, lineNumbers, wordWrap]);
  const { responsePlace, responseSizeBelow, responseSizeBeside } = settings;
  const answerLayout = useMemo<AnswerLayout>(() => ({ place: responsePlace, below: responseSizeBelow, beside: responseSizeBeside }), [responsePlace, responseSizeBelow, responseSizeBeside]);
  /** One at a time: the last one is what stays. */
  const sizing = useRef<Promise<unknown>>(Promise.resolve());
  const onAnswerSize = useCallback((place: AnswerPlace, percent: number) => {
    const keep = () => commands.changeSetting({ kind: "responseSize", value: { place, percent } });
    sizing.current = sizing.current.then(keep, keep);
  }, []);
  const onWrite = useCallback((id: number, write: (now: Written) => Partial<Written>) => setTabs((now) => edited(now, id, write)), [setTabs]);
  const reload = useRef(requests.reload);
  reload.current = requests.reload;
  const onReload = useCallback((request: string) => void reload.current(request), []);
  const paste = useRef(pasteCurl);
  paste.current = pasteCurl;
  const onPasteCurl = useCallback((into: number, text: string) => {
    void paste.current(text, null, into).then((problem) => {
      // There it can be corrected, and it says why.
      if (problem !== null) setDialog({ kind: "pasteCurl", text, into });
    });
  }, []);
  /** A send was refused until this is reviewed. Nothing is sent once it is: the person asks again. */
  const onReview = useCallback((tab: number, number: number) => {
    void commands.readReview(number).then((result) => {
      if (result.status === "error") return setFailure(result.error);
      const review = result.data;
      // Let go: sending again makes another one.
      if (review === null) return setFailure({ kind: "folder", problem: { kind: "noReview" } });
      setDialog((now) => now ?? { kind: "review", review, tab });
    });
  }, []);
  const onMakeVariable = (selected: Selected) => {
    const environment = variables?.environment ?? null;
    if (environment !== null) setDialog({ kind: "makeVariable", selected, environment });
  };
  const sent = useRef(showSent);
  sent.current = showSent;
  const onShowSent = useCallback((id: number) => sent.current(id), []);
  const onCloseNotice = useCallback((id: number, notice: "pasted" | "missing") => setTabs((now) => noticeClosed(now, id, notice)), [setTabs]);

  const onKeepExample = useCallback((request: string, send: number) => setDialog({ kind: "example", request, send }), []);
  const onDeleteExample = useCallback((request: string, { own, name }: ExampleItem) => setDialog({ kind: "deleteExample", request, own, name }), []);

  /** Closes the dialog once what it asked for is done. */
  const andClose = async (asked: Promise<string | null>) => {
    const failure = await asked;
    if (failure === null) setDialog(null);
    return failure;
  };
  const front = () => {
    if (dialog === null) {
      const [first] = asks;
      return first === undefined ? null : <SendAskDialog key={`${first.tab}-${first.ask.kind === "asking" ? first.ask.number : first.ask.kind}`} ask={first.ask} onAnswer={(answer) => handles.current.get(first.tab)?.answer(answer)} />;
    }
    switch (dialog.kind) {
      case "palette":
        return (
          <CommandPalette
            mode={dialog.mode}
            unavailable={unavailable}
            isOn={(id) => (id === "toggle_auto_save" ? settings.editorAutoSave : null)}
            onMode={(mode) => setDialog({ kind: "palette", mode })}
            onCancel={() => setDialog(null)}
            onRun={(id) => {
              setDialog(null);
              // Once the palette has gone and given the focus back: a command may move it.
              requestAnimationFrame(() => latest.current.run(id));
            }}
            onGoTo={(target) => {
              setDialog(null);
              requestAnimationFrame(() => latest.current.goTo(target));
            }}
          />
        );
      case "settings":
        return (
          <SettingsDialog
            category={dialog.category}
            settings={settings}
            problem={problem}
            update={update}
            onCategory={(category) => setDialog({ kind: "settings", category })}
            onCheckUpdate={() => void checkForUpdate()}
            onUpdate={(offer) => void askToUpdate(offer)}
            onShowCalls={() => {
              setDialog(null);
              run("show_agents");
            }}
            onClose={() => setDialog(null)}
          />
        );
      case "update":
        return <UpdateDialog offer={dialog.offer} keeps={dialog.keeps} warnings={dialog.warnings} onKeep={keepNow} onClose={() => setDialog(null)} />;
      case "discard": {
        const { closing, lost, names } = dialog;
        const several = lost.length > 1;
        const [only] = several ? [] : lost;
        // The window closes with all that was closed: nothing can be opened again.
        const text = () => {
          const what = { count: lost.length, name: only && tabName(t, only) };
          if (closing === "window") return several ? t("discard.textSeveral", what) : t("discard.text", what);
          const again = several ? t("discard.againSeveral", what) : t("discard.again", what);
          return names.length === 0 ? again : t("discard.without", { again, names: names.join(", ") });
        };
        return (
          <ConfirmDialog
            title={several ? t("discard.titleSeveral", { count: lost.length }) : t("discard.title")}
            text={text()}
            confirm={closing === "window" ? t("discard.confirm") : t("discard.confirmTab")}
            cancel={t("discard.cancel")}
            other={
              only && {
                label: t("discard.save"),
                onSelect: () => {
                  setDialog(null);
                  void save(only, { kind: "close", closing });
                },
              }
            }
            onConfirm={() => {
              if (closing === "window") {
                setDialog(null);
                void close(closing);
                return;
              }
              // The question goes with the tabs, not before them.
              void close(closing).finally(() => setDialog(null));
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "forget":
        return (
          <ConfirmDialog
            title={t("forget.title")}
            text={t("forget.text", { what: forgotten(dialog.lost) })}
            confirm={t("forget.confirm")}
            cancel={t("discard.cancel")}
            onConfirm={() => {
              setDialog(null);
              void close("window");
            }}
            onCancel={() => setDialog(null)}
          />
        );
      case "save": {
        const { tab, next } = dialog;
        const { tree } = requests;
        if (tree === null) return null;
        const wanted = (tab.place.kind === "new" ? tab.place.folder : null) ?? folderSelected(requests.view);
        const there = wanted !== null && !isTeam(wanted) && tree.folders.some(({ id }) => id === wanted);
        return (
          <SaveDialog
            tree={tree}
            folder={there ? wanted : null}
            name={suggestedName(tab.address)}
            credentials={async () => {
              const result = await commands.credentialsToSave(editedItem(tab));
              return result.status === "ok" ? result.data : [];
            }}
            onSave={async (place, name) => {
              const failure = await requests.saveNew(tab.id, place, name);
              if (failure === null) {
                setDialog(null);
                goOn(next);
              }
              return failure;
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "overwrite": {
        const { tab, next } = dialog;
        const gone = changeOf(tab, changed)?.kind === "gone";
        const name = tabName(t, tab);
        return (
          <ConfirmDialog
            title={t(gone ? "overwrite.titleGone" : "overwrite.title")}
            text={t(gone ? "overwrite.textGone" : "overwrite.text", { name })}
            confirm={t(gone ? "overwrite.confirmGone" : "overwrite.confirm")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              void save(tab, next, true);
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "pasteCurl": {
        const { text, into } = dialog;
        return <PasteCurlDialog text={text} onPaste={(text, shell) => andClose(pasteCurl(text, shell, into))} onCancel={() => setDialog(null)} />;
      }
      case "copyCurl": {
        const { tab } = dialog;
        return <CopyCurlDialog onWrite={(shell, secrets) => commands.copyAsCurl(draftItem(tab), shell, secrets)} onCancel={() => setDialog(null)} />;
      }
      case "copyCode": {
        const { tab } = dialog;
        return <CopyCodeDialog onWrite={(language, shell, secrets) => commands.copyAsCode(draftItem(tab), language, shell, secrets)} onCancel={() => setDialog(null)} />;
      }
      case "copyK6": {
        const { folder, name, environment } = dialog;
        return <CopyK6Dialog name={name} environment={environment} onWrite={(times, seconds) => commands.copyAsK6(folder, times, seconds, environment?.id ?? null)} onCancel={() => setDialog(null)} />;
      }
      case "importPostman":
        return (
          <PostmanDialog
            onImported={async (made) => {
              setDialog(null);
              flushSync(() => setPanel(REQUESTS));
              await Promise.all([requests.showNew(made.collections), refreshEnvironments()]);
              // The only one that came is the one they need, unless they are in another.
              const [only, ...others] = made.environments;
              if (only !== undefined && others.length === 0 && environments?.chosen.kind === "none") await chooseEnvironment(only);
            }}
            onCancel={() => setDialog(null)}
          />
        );
      case "clearHistory":
        return (
          <ConfirmDialog
            title={t("history.clearTitle")}
            text={t("history.clearText")}
            confirm={t("history.clearConfirm")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              history.clear();
            }}
            onCancel={() => setDialog(null)}
          />
        );
      case "newEnvironment": {
        const { inside } = dialog;
        return (
          <NameDialog
            title={inside === null ? t("environment.newTitle") : t("environment.newTitleIn", { name: nameOf({ kind: "folder", id: inside }) })}
            initial=""
            confirm={t("tree.create")}
            onName={async (name) => {
              const result = await commands.createEnvironment(name, inside);
              if (result.status === "error") return errorText(t, result.error);
              await chooseEnvironment(result.data);
              setDialog(null);
              await editEnvironment(result.data);
              return null;
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "openFolder":
        return (
          <OpenFolderDialog
            onChoose={async () => {
              const result = await commands.chooseFolder();
              if (result.status === "ok") return result.data;
              setFailure(result.error);
              return null;
            }}
            onOpen={openFolder}
            onCancel={() => setDialog(null)}
          />
        );
      case "review": {
        const { review, tab } = dialog;
        return (
          <ReviewDialog
            key={review.number}
            review={review}
            onTrust={async () => {
              const result = await commands.trustReview(review.number);
              if (result.status === "error") return errorText(t, result.error);
              if (tab !== null) handles.current.get(tab)?.reviewed();
              setDialog(null);
              return null;
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "stopTrusting": {
        const { team, name } = dialog;
        return (
          <ConfirmDialog
            title={t("folders.stopTitle", { name })}
            text={t("folders.stopText")}
            confirm={t("folders.stopTrusting")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              void commands.stopTrusting(team).then((result) => {
                if (result.status === "error") setFailure(result.error);
              });
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "closeFolder": {
        const { team, name } = dialog;
        return (
          <ConfirmDialog
            title={t("folders.closeTitle", { name })}
            text={t("folders.closeText")}
            confirm={t("folders.close")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              void requests.closeFolder(team, name).then(async (isClosed) => {
                const chosen = environments?.state.active ?? null;
                if (isClosed && chosen !== null && teamOf(chosen) === team) await chooseEnvironment(null);
                await refreshEnvironments();
              });
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "environment": {
        const { id, says, missing } = dialog;
        return (
          <EnvironmentDialog
            id={id}
            says={says}
            missing={missing}
            types={typesOf(environments?.state ?? null, id)}
            tunnels={tunnelsOf(environments?.state ?? null, id)}
            onChooseFile={async () => {
              const result = await commands.chooseCertificateFile();
              if (result.status === "ok") return result.data;
              setNotDone(errorText(t, result.error));
              return null;
            }}
            onSave={async (form) => {
              const { now, typed, renamed } = savedOf(form, says);
              const result = await commands.saveEnvironment(id, says, now, typed, renamed);
              await refreshEnvironments();
              if (result.status === "ok") {
                setDialog(null);
                return null;
              }
              return errorText(t, result.error);
            }}
            onDelete={() => setDialog({ kind: "deleteEnvironment", id, name: says.name ?? id })}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "duplicateEnvironment": {
        const { id, name, secrets } = dialog;
        return (
          <DuplicateEnvironmentDialog
            name={name}
            isTeams={teamOf(id) !== null}
            secrets={secrets}
            onDuplicate={async (copy, withSecrets) => {
              const result = await commands.duplicateEnvironment(id, copy, withSecrets);
              if (result.status === "error") return errorText(t, result.error);
              await chooseEnvironment(result.data);
              setDialog(null);
              // Where it goes is usually what has to change, and it says which secrets are missing.
              await editEnvironment(result.data);
              return null;
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "compareEnvironments":
        return <EnvironmentColumns environments={environments?.state.environments ?? NO_ENVIRONMENTS} chosen={environments?.state.active ?? null} onClose={() => setDialog(null)} />;
      case "makeVariable": {
        const { selected, environment } = dialog;
        return (
          <MakeVariableDialog
            selected={selected}
            environment={environment.name}
            taken={variables?.all.map(({ name }) => name) ?? []}
            onMake={async (name, place) => {
              const isOpen = () => dialogNow.current === dialog;
              // The dialog says it, or the window if it was closed meanwhile.
              const say = (why: string) => {
                if (isOpen()) return why;
                setNotDone(why);
                return null;
              };
              setNotDone(null);
              const opened = await commands.openEnvironment(environment.id);
              // Cancelled in time: nothing is made.
              if (!isOpen()) return null;
              if (opened.status === "error") return say(errorText(t, opened.error));
              const says = opened.data;
              // Somebody else may have written it since.
              if (Object.keys(says.variables).some((one) => one.toLowerCase() === name.toLowerCase())) return say(t("variables.exists", { name }));
              const isKept = place === "keychain";
              const value: ValueItem = isKept ? { kind: "secret", value: place } : { kind: "text", value: asWritten(selected.text) };
              const result = await commands.saveEnvironment(environment.id, says, { ...says, variables: { ...says.variables, [name]: value } }, isKept ? [{ name, secret: selected.text }] : [], []);
              await refreshEnvironments();
              if (result.status === "error") return say(errorText(t, result.error));
              // Cancelled too late, the variable stays: to take it away would be to write the file
              // again. The text does not change: that would take the focus from where the person went.
              if (!isOpen() || !selected.isThere()) return say(t("variables.notWritten", { name, written: `{{${name}}}` }));
              // The dialog has to be gone before: while it is there the field is inert, and what
              // is written in it is lost. The next frame may come before React has taken it away.
              flushSync(() => setDialog((now) => (now === dialog ? null : now)));
              selected.replace(`{{${name}}}`);
              return null;
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "cookies":
        return <CookiesDialog environment={dialog.id} name={dialog.name} onClose={() => setDialog(null)} />;
      case "networkProfiles":
        return <NetworkProfilesDialog onChanged={() => void refreshEnvironments()} onClose={() => setDialog(null)} />;
      case "example": {
        const { request, send } = dialog;
        return (
          <ExampleDialog
            send={send}
            fontSize={settings.editorFontSize}
            onSave={async (proposed, name) => {
              const result = await commands.saveExample(request, proposed, name);
              if (result.status === "error") return errorText(t, result.error);
              setDialog(null);
              await requests.refresh();
              return null;
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "deleteExample": {
        const { request, own, name } = dialog;
        return (
          <ConfirmDialog
            title={t("tree.deleteTitle", { name })}
            text={t("examples.deleteText")}
            confirm={t("tree.delete")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              void commands.deleteExample(request, own).then(async (result) => {
                if (result.status === "error") setFailure(result.error);
                await requests.refresh();
              });
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "deleteEnvironment": {
        const { id, name } = dialog;
        return (
          <ConfirmDialog
            title={t("tree.deleteTitle", { name })}
            text={t("environment.deleteText")}
            confirm={t("tree.delete")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              setNotDone(null);
              void commands.deleteEnvironment(id).then(async (result) => {
                if (result.status === "error") {
                  const problem = errorText(t, result.error);
                  setNotDone(result.error.kind === "cookiesStillKept" ? t("environment.notDeleted", { name, problem }) : problem);
                }
                else if (environments?.state.active === id) await chooseEnvironment(null);
                await refreshEnvironments();
              });
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "folder": {
        const { inside } = dialog;
        return (
          <NameDialog
            title={inside === null ? t("tree.collectionTitle") : t(isTeam(inside) ? "folders.collectionTitle" : "tree.folderTitle", { name: nameOf({ kind: "folder", id: inside }) })}
            initial=""
            confirm={t("tree.create")}
            onName={(name) => andClose(requests.createFolder(inside, name))}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "rename": {
        const { item, name } = dialog;
        return (
          <NameDialog
            title={t("tree.renameTitle", { name })}
            initial={name}
            confirm={t("tree.rename")}
            onName={(next) => andClose(requests.rename(item, next))}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "move": {
        const { items: all } = dialog;
        const { tree } = requests;
        const [item] = all;
        if (tree === null || item === undefined) return null;
        // With several, some may be done: why the others are not is said in the panel.
        const moveAll = (inside: string | null) => (all.length === 1 ? andClose(requests.move(item, nameOf(item), inside)) : andClose(requests.moveTo(all, inside).then(() => null)));
        const title = all.length === 1 ? t("tree.moveTitle", { name: nameOf(item) }) : t("tree.moveAllTitle", { count: all.length });
        return <MoveDialog tree={tree} items={all} title={title} onMove={moveAll} onCancel={() => setDialog(null)} />;
      }
      case "sort": {
        const { inside, name } = dialog;
        return (
          <ConfirmDialog
            title={name === null ? t("tree.sortCollectionsTitle") : t("tree.sortTitle", { name })}
            text={t("tree.sortText")}
            confirm={t("tree.sortConfirm")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              void requests.sort(inside);
            }}
            onCancel={() => setDialog(null)}
          />
        );
      }
      case "delete": {
        const { items: all } = dialog;
        const [item] = all;
        if (item === undefined) return null;
        const one = item.kind === "folder" ? "tree.deleteFolder" : "tree.deleteRequest";
        // A folder may have some that are not in sight.
        const count = requests.tree === null ? 0 : requestsIn(requests.tree, all);
        return (
          <ConfirmDialog
            title={all.length === 1 ? t("tree.deleteTitle", { name: nameOf(item) }) : t("tree.deleteAllTitle", { count: all.length })}
            text={all.length === 1 ? t(one, { count }) : t(all.some(({ kind }) => kind === "folder") ? "tree.deleteAllFolders" : "tree.deleteAllRequests", { names: namesInText(t, all.map(nameOf)), count })}
            confirm={t("tree.delete")}
            cancel={t("dialog.cancel")}
            onConfirm={() => {
              setDialog(null);
              void requests.remove(all);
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

  const offer = offered(update);
  return (
    <div className="app" data-side-panel={panel.kind} data-sidebar-side={settings.sidebar}>
      <TitleBar blocked={blocked} onSearch={() => run("command_palette")} onClose={() => void askToClose("window")} />
      {/* What a dialog blocks: everything but the title bar, which moves and closes the window. */}
      <div className="app-regions" inert={blocked}>
        <ActivityBar
          panel={panel}
          settingsOpen={dialog?.kind === "settings"}
          onPress={(view) => setPanel((now) => pressed(now, view))}
          onSettings={() => run("open_settings")}
        />
        {panel.kind === "requests" && (
          <RequestsPanel
            tree={requests.tree}
            view={requests.view}
            problem={requests.problem}
            doing={requests.doing}
            actions={actions}
            onView={requests.setView}
            onNew={() => run("new_request")}
            onImport={() => run("import_postman")}
            onHide={() => run("toggle_side_panel")}
          />
        )}
        {panel.kind === "history" && (
          <HistoryPanel history={history} asked={historyAsked} onAnswered={() => setHistoryAsked(0)} onOpen={(id) => void openPast(id)} onClear={() => run("clear_history")} onHide={() => run("toggle_side_panel")} />
        )}
        {panel.kind === "agents" && (
          <AgentsPanel
            asked={agentsAsked}
            onAnswered={() => setAgentsAsked(0)}
            onSettings={() => setDialog({ kind: "settings", category: "agents" })}
            onHide={() => run("toggle_side_panel")}
          />
        )}
        <main className="main">
          <TabStrip
            tabs={tabs}
            onActivate={(id) => setTabs((now) => activated(now, id))}
            onClose={(ids) => void askToClose(ids)}
            onMove={(id, to) => setTabs((now) => moved(now, id, to))}
            onCopyCurl={(id) => copyAs("copyCurl", id)}
            onCopyCode={(id) => copyAs("copyCode", id)}
            onShowSent={showSent}
            onDuplicate={duplicateTab}
            onPin={pinTab}
            onReopen={closedTabs.canReopen ? () => run("reopen_tab") : null}
          />
          {offer !== null && offer.version !== putOff && <UpdateNotice offer={offer} onUpdate={() => void askToUpdate(offer)} onLater={() => setPutOff(offer.version)} />}
          {open.status === "error" && open.error.kind !== "noPersonalFolder" && (
            <p className="notice" role="alert">
              {errorText(t, open.error)}
            </p>
          )}
          {failure !== null && (
            <p className="notice" role="alert">
              {t(failure.kind === "history" ? "errors.history" : "errors.window", { detail: errorText(t, failure) })}
            </p>
          )}
          {history.notDeleted !== null && (
            <p className="notice" role="alert">
              {t("errors.historyNotDeleted", { detail: errorText(t, history.notDeleted) })}
            </p>
          )}
          {history.notKept !== null && (
            <p className="notice" role="alert">
              {t("errors.historyNotKept", { detail: historyProblemText(t, history.notKept) })}
            </p>
          )}
          {(environmentsProblem !== null || notDone !== null) && (
            <p className="notice" role="alert">
              {t("errors.environments", { detail: notDone ?? (environmentsProblem === null ? "" : errorText(t, environmentsProblem)) })}
            </p>
          )}
          {chosenEnvironment !== null && <CookiesNotice environment={chosenEnvironment.id} name={chosenEnvironment.name} />}
          <div className="workspace">
            {tabs.tabs.length === 0 && <WelcomeScreen onCommand={run} />}
            <VariablesProvider variables={variables} handle={inField} onEditEnvironment={environmentActions.edit} onChanged={refreshEnvironments} onMake={onMakeVariable}>
              {tabs.tabs.map((tab) => (
                <RequestTab
                  key={tab.id}
                  draft={tab}
                  active={tab.id === tabs.active}
                  preferences={preferences}
                  environments={environments}
                  environmentActions={environmentActions}
                  change={changeOf(tab, changed)}
                  notSaved={requests.notSaved?.tab === tab.id ? requests.notSaved.reason : null}
                  onReload={onReload}
                  onWrite={onWrite}
                  onHandle={onHandle}
                  onAsk={onAsk}
                  onReview={onReview}
                  onPasteCurl={onPasteCurl}
                  onCloseNotice={onCloseNotice}
                  onShowSent={onShowSent}
                  files={requests.tree}
                  onKeepExample={onKeepExample}
                  onDeleteExample={onDeleteExample}
                answerLayout={answerLayout}
                onAnswerSize={onAnswerSize}
                />
              ))}
            </VariablesProvider>
          </div>
        </main>
      </div>
      {front()}
    </div>
  );
}
