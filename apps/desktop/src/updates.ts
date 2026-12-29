// The page's side of the app's updates, the parts that need no window. The core looks for an
// update, checks it and installs it (`src-tauri/src/update.rs`); the page asks, shows what it
// answers and passes on what the person chooses. After SpelaionSSH's.
import type { UpdateCheckItem_Serialize as UpdateCheckItem } from "./bindings";

/** What this window knows of updates. */
export type UpdateState =
  | { readonly kind: "unknown" }
  | { readonly kind: "checking" }
  | { readonly kind: "checked"; readonly found: UpdateCheckItem }
  /** Why, in words. */
  | { readonly kind: "failed"; readonly text: string };

/** An update that can be installed, as the last check offered it. */
export type Offer = Extract<UpdateCheckItem, { kind: "available" }>;

/** The update that the last check found, if it found one. */
export function offered(state: UpdateState): Offer | null {
  return state.kind === "checked" && state.found.kind === "available" ? state.found : null;
}

/** Where the installation of one is. */
export type InstallStep =
  | { readonly kind: "asking" }
  | { readonly kind: "downloading"; readonly received: number; readonly total: number | null }
  | { readonly kind: "installing" }
  | { readonly kind: "failed"; readonly text: string };

/** Whether the person can leave it there: not once they said yes, until it ends. */
export function canLeave(step: InstallStep): boolean {
  return step.kind === "asking" || step.kind === "failed";
}

/** How much has arrived, in whole percent; `null` when its size is not known. */
export function percent(received: number, total: number | null): number | null {
  if (total === null || total <= 0) return null;
  return Math.min(100, Math.floor((received / total) * 100));
}

/** What the core is asked, in order. Each gives why it could not, in words, or `null`. */
export type Installing = {
  readonly download: () => Promise<string | null>;
  /** Keeps the open tabs as they are now. */
  readonly keep: () => Promise<unknown>;
  /** The app ends in it. */
  readonly install: () => Promise<string | null>;
};

/** Installs an update that the person said yes to, telling each step. Nothing is installed when
 *  they have left by the time it has arrived: they closed the window, or are asked if they do. */
export async function installing(asked: Installing, isThere: () => boolean, tell: (step: InstallStep) => void): Promise<void> {
  tell({ kind: "downloading", received: 0, total: null });
  const notDownloaded = await asked.download();
  if (!isThere()) return;
  if (notDownloaded !== null) return tell({ kind: "failed", text: notDownloaded });
  tell({ kind: "installing" });
  await asked.keep();
  if (!isThere()) return;
  const notInstalled = await asked.install();
  if (notInstalled !== null && isThere()) tell({ kind: "failed", text: notInstalled });
}
