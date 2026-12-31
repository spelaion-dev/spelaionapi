// The settings' logic that needs no window: which control a refused setting belongs to, and
// what a number typed in the page is. The core reads, checks and saves the file; the window
// applies what was saved when it hears `settingsChanged`. After SpelaionSSH's (`a854f14`).
import type { FileProblemItem_Serialize as FileProblemItem, SettingChangeItem, SettingsItem } from "./bindings";

export type Settings = SettingsItem;
/** One setting changed: the core makes the change on the file as it is then. */
export type SettingChange = SettingChangeItem;

/** The categories of the Settings dialog, in its list's order. */
export const SETTINGS_CATEGORIES = ["appearance", "editor", "history", "proxy", "servers", "agents", "shortcuts", "updates"] as const;
export type SettingsCategory = (typeof SETTINGS_CATEGORIES)[number];

/** The control of a setting the core refused, by its place in the file. */
export function fieldOf(place: string): keyof Settings | null {
  switch (place) {
    case "appearance.interface_size":
      return "interfaceSize";
    case "editor.font":
      return "editorFont";
    case "editor.font_size":
      return "editorFontSize";
    case "response.size_below":
      return "responseSizeBelow";
    case "response.size_beside":
      return "responseSizeBeside";
    case "proxy.host":
      return "proxyHost";
    case "proxy.port":
      return "proxyPort";
    case "proxy.user":
      return "proxyUser";
    case "proxy.skip":
      return "proxySkip";
    case "shortcuts":
      return "shortcuts";
    default:
      return null;
  }
}

/** The settings that a page of the dialog says are refused at their own control. */
const AT_THEIR_CONTROL: { readonly [category in SettingsCategory]: readonly (keyof Settings)[] } = {
  appearance: [],
  editor: ["editorFont", "editorFontSize"],
  history: [],
  proxy: ["proxyHost", "proxyPort", "proxyUser", "proxySkip"],
  servers: [],
  agents: [],
  shortcuts: [],
  updates: [],
};

export function isAtItsControl(category: SettingsCategory, field: keyof Settings | null): boolean {
  return field !== null && AT_THEIR_CONTROL[category].includes(field);
}

/** The hosts that a person wrote, one a line or as in a variable: `a.test, b.test`. */
export function hostsOf(text: string): string[] {
  return text.split(/[\s,;]+/).filter((host) => host !== "");
}

/** The range a typed number must be in, for its translation. */
export type NumberProblem = { readonly min: number; readonly max: number };

/** A whole number from `min` to `max`, as typed; or the range it must be in. */
export function wholeNumber(text: string, min: number, max: number): { readonly value: number } | { readonly problem: NumberProblem } {
  const trimmed = text.trim();
  const value = /^\d+$/.test(trimmed) ? Number(trimmed) : Number.NaN;
  if (!Number.isSafeInteger(value) || value < min || value > max) return { problem: { min, max } };
  return { value };
}

/** The settings as the window has them: what it read, or what was saved since. */
export type SettingsNow = { readonly settings: Settings; readonly problem: FileProblemItem | null };

/**
 * Keeps a window on the settings saved last. It read them before it listened (`main.tsx`), so a
 * save in between would be missed: once `listen` has registered, they are read again. A save
 * after that comes as an event, applied as it comes.
 *
 * The read is dropped when an event was heard while it was on its way. Its reply and the event
 * travel apart (an event is script the core runs in the page, a command's reply comes back over
 * the IPC protocol), so the reply of a read that took the file before a save can arrive after
 * that save's event, and would put the old settings back for good.
 *
 * `listen` resolves to what stops it. Returns what reads them again, for when the person may have
 * changed the file by hand, and what stops following.
 */
export function followSettings(
  listen: (heard: (now: SettingsNow) => void) => Promise<() => void>,
  read: () => Promise<SettingsNow | null>,
  apply: (now: SettingsNow) => void,
): { readonly refresh: () => Promise<void>; readonly stop: () => void } {
  let live = true;
  let heard = 0;
  const listening = listen((now) => {
    if (!live) return;
    heard += 1;
    apply(now);
  });
  const refresh = async () => {
    const before = heard;
    const now = await read();
    if (live && now !== null && heard === before) apply(now);
  };
  void listening.then(refresh);
  return {
    refresh,
    stop: () => {
      live = false;
      void listening.then((stop) => stop());
    },
  };
}
