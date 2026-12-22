// The settings' logic that needs no window: which control a refused setting belongs to, and
// what a number typed in the page is. The core reads, checks and saves the file; the window
// applies what was saved when it hears `settingsChanged`. After SpelaionSSH's (`a854f14`).
import type { FileProblemItem_Serialize as FileProblemItem, SettingsItem } from "./bindings";

export type Settings = SettingsItem;

/** The categories of the Settings dialog, in its list's order. */
export const SETTINGS_CATEGORIES = ["appearance", "editor", "shortcuts"] as const;
export type SettingsCategory = (typeof SETTINGS_CATEGORIES)[number];

/** The control of a setting the core refused, by its place in the file. */
export function fieldOf(place: string): keyof Settings | null {
  switch (place) {
    case "appearance.interface_size":
      return "interfaceSize";
    case "editor.font_size":
      return "editorFontSize";
    case "shortcuts":
      return "shortcuts";
    default:
      return null;
  }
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

/** `settings` with one field changed. */
export function withField<K extends keyof Settings>(settings: Settings, field: K, value: Settings[K]): Settings {
  return { ...settings, [field]: value };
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
 * `listen` resolves to what stops it. Returns what stops following.
 */
export function followSettings(
  listen: (heard: (now: SettingsNow) => void) => Promise<() => void>,
  read: () => Promise<SettingsNow | null>,
  apply: (now: SettingsNow) => void,
): () => void {
  let live = true;
  let heard = 0;
  const listening = listen((now) => {
    if (!live) return;
    heard += 1;
    apply(now);
  });
  void listening.then(async () => {
    const before = heard;
    const now = await read();
    if (live && now !== null && heard === before) apply(now);
  });
  return () => {
    live = false;
    void listening.then((stop) => stop());
  };
}
