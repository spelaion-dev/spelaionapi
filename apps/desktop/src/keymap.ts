// The app's commands and their keys: every command the palette offers, the key each has by
// default, and the person's own keys from the settings (`[shortcuts]`). Keys are written
// `Ctrl+Shift+P` (Ctrl stands for Cmd on macOS), the same as the core checks them. After
// SpelaionSSH's (`a854f14`).

/** Going to a tab by its place in the strip. */
export type NumberedTab = `go_to_tab_${1 | 2 | 3 | 4 | 5 | 6 | 7 | 8}`;

/** A command of the app, by the id `[shortcuts]` names it with. */
export type CommandId =
  | "new_request"
  | "save_request"
  | "save_all"
  | "toggle_auto_save"
  | "send_request"
  | "cancel_request"
  | "save_response"
  | "save_example"
  | "format_body"
  | "show_variable"
  | "make_variable"
  | "move_response"
  | "only_request"
  | "only_response"
  | "older_response"
  | "newer_response"
  | "paste_curl"
  | "copy_as_curl"
  | "copy_as_code"
  | "import_postman"
  | "choose_environment"
  | "new_environment"
  | "edit_environment"
  | "duplicate_environment"
  | "compare_environments"
  | "delete_environment"
  | "show_cookies"
  | "network_profiles"
  | "filter_requests"
  | "new_collection"
  | "sort_collections"
  | "new_folder"
  | "rename_item"
  | "duplicate_item"
  | "move_item"
  | "move_item_up"
  | "move_item_down"
  | "delete_item"
  | "sort_folder"
  | "open_folder"
  | "review_folder"
  | "stop_trusting"
  | "close_folder"
  | "show_history"
  | "show_request_history"
  | "clear_history"
  | "show_agents"
  | "go_to"
  | "search_inside"
  | "command_palette"
  | "toggle_side_panel"
  | "open_settings"
  | "close_tab"
  | "next_tab"
  | "previous_tab"
  | "reopen_tab"
  | "duplicate_tab"
  | "pin_tab"
  | "move_tab_right"
  | "move_tab_left"
  | NumberedTab
  | "last_tab"
  | "next_region"
  | "previous_region"
  | "full_screen";

/** A command: its id and its key by default (`""` for none, offered in the palette only). */
export type CommandSpec = { readonly id: CommandId; readonly keys: string };

/** Every command, in the palette's order when nothing is typed. */
export const COMMANDS: readonly CommandSpec[] = [
  { id: "new_request", keys: "Ctrl+T" },
  { id: "save_request", keys: "Ctrl+S" },
  { id: "save_all", keys: "Ctrl+Alt+S" },
  { id: "toggle_auto_save", keys: "" },
  { id: "send_request", keys: "Ctrl+Enter" },
  { id: "cancel_request", keys: "" },
  { id: "save_response", keys: "" },
  { id: "save_example", keys: "" },
  { id: "format_body", keys: "Shift+Alt+F" },
  { id: "show_variable", keys: "Ctrl+." },
  { id: "make_variable", keys: "" },
  { id: "move_response", keys: "Ctrl+Alt+L" },
  { id: "only_request", keys: "Ctrl+Alt+R" },
  { id: "only_response", keys: "Ctrl+Alt+M" },
  { id: "older_response", keys: "Ctrl+Alt+PageUp" },
  { id: "newer_response", keys: "Ctrl+Alt+PageDown" },
  { id: "paste_curl", keys: "" },
  { id: "copy_as_curl", keys: "" },
  { id: "copy_as_code", keys: "" },
  { id: "import_postman", keys: "" },
  { id: "choose_environment", keys: "Ctrl+E" },
  { id: "new_environment", keys: "" },
  { id: "edit_environment", keys: "" },
  { id: "duplicate_environment", keys: "" },
  { id: "compare_environments", keys: "" },
  { id: "delete_environment", keys: "" },
  { id: "show_cookies", keys: "" },
  { id: "network_profiles", keys: "" },
  { id: "filter_requests", keys: "Ctrl+Shift+E" },
  { id: "new_collection", keys: "" },
  { id: "new_folder", keys: "" },
  { id: "rename_item", keys: "" },
  { id: "duplicate_item", keys: "" },
  { id: "move_item", keys: "" },
  { id: "move_item_up", keys: "" },
  { id: "move_item_down", keys: "" },
  { id: "delete_item", keys: "" },
  { id: "sort_folder", keys: "" },
  { id: "sort_collections", keys: "" },
  { id: "open_folder", keys: "" },
  { id: "review_folder", keys: "" },
  { id: "stop_trusting", keys: "" },
  { id: "close_folder", keys: "" },
  { id: "show_history", keys: "Ctrl+Shift+H" },
  { id: "show_request_history", keys: "" },
  { id: "clear_history", keys: "" },
  { id: "show_agents", keys: "Ctrl+Shift+Y" },
  { id: "go_to", keys: "Ctrl+Shift+D" },
  { id: "search_inside", keys: "Ctrl+Shift+F" },
  { id: "command_palette", keys: "Ctrl+Shift+P" },
  { id: "toggle_side_panel", keys: "Ctrl+B" },
  { id: "open_settings", keys: "Ctrl+," },
  { id: "close_tab", keys: "Ctrl+W" },
  { id: "next_tab", keys: "Ctrl+PageDown" },
  { id: "previous_tab", keys: "Ctrl+PageUp" },
  { id: "reopen_tab", keys: "Ctrl+Shift+T" },
  { id: "duplicate_tab", keys: "Ctrl+Alt+D" },
  { id: "pin_tab", keys: "Ctrl+Alt+P" },
  { id: "move_tab_right", keys: "Ctrl+Shift+PageDown" },
  { id: "move_tab_left", keys: "Ctrl+Shift+PageUp" },
  { id: "go_to_tab_1", keys: "Ctrl+1" },
  { id: "go_to_tab_2", keys: "Ctrl+2" },
  { id: "go_to_tab_3", keys: "Ctrl+3" },
  { id: "go_to_tab_4", keys: "Ctrl+4" },
  { id: "go_to_tab_5", keys: "Ctrl+5" },
  { id: "go_to_tab_6", keys: "Ctrl+6" },
  { id: "go_to_tab_7", keys: "Ctrl+7" },
  { id: "go_to_tab_8", keys: "Ctrl+8" },
  { id: "last_tab", keys: "Ctrl+9" },
  { id: "next_region", keys: "Ctrl+F6" },
  { id: "previous_region", keys: "Ctrl+Shift+F6" },
  { id: "full_screen", keys: "F11" },
];

/** Keys that writing needs, which no command may take: the editor's own and the clipboard's. */
export const RESERVED: readonly string[] = [
  "Ctrl+A",
  "Ctrl+C",
  "Ctrl+D",
  "Ctrl+F",
  "Ctrl+V",
  "Ctrl+X",
  "Ctrl+Y",
  "Ctrl+Z",
  "Ctrl+Shift+Z",
];

const NAMED = new Set([
  "Enter", "Escape", "Tab", "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown",
  "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Space", "F1", "F2", "F3", "F4", "F5", "F6",
  "F7", "F8", "F9", "F10", "F11", "F12",
]);

function isFunctionKey(key: string): boolean {
  return /^F([1-9]|1[0-2])$/.test(key);
}

/** The keys of a key press, as `[shortcuts]` writes them; `null` for a modifier alone or a key
 *  no shortcut can have. Letters are upper case; Space is named. */
export function keysOf(event: Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "shiftKey" | "altKey" | "key">): string | null {
  if (["Control", "Shift", "Alt", "Meta", "OS", "AltGraph", "Dead", "Unidentified"].includes(event.key)) return null;
  const key = event.key === " " ? "Space" : event.key.length === 1 ? event.key.toUpperCase() : event.key;
  if (key.length !== 1 && !NAMED.has(key)) return null;
  const parts = [event.ctrlKey || event.metaKey ? "Ctrl" : null, event.shiftKey ? "Shift" : null, event.altKey ? "Alt" : null];
  return [...parts.filter((part) => part !== null), key].join("+");
}

/** Whether `keys` can be a shortcut: `""`, or Ctrl, Shift and Alt each once then one key, and
 *  never what a person types (no Ctrl or Alt) unless it is a function key. The core
 *  checks the same. */
export function isShortcut(keys: string): boolean {
  if (keys === "") return true;
  const parts = keys.endsWith("++") ? [...keys.slice(0, -2).split("+").filter((p) => p !== ""), "+"] : keys.split("+");
  const key = parts[parts.length - 1] ?? "";
  const modifiers = parts.slice(0, -1);
  if (new Set(modifiers).size !== modifiers.length || modifiers.some((m) => !["Ctrl", "Shift", "Alt"].includes(m))) return false;
  if (!(key.length === 1 && key.trim() !== "") && !NAMED.has(key)) return false;
  return modifiers.includes("Ctrl") || modifiers.includes("Alt") || isFunctionKey(key);
}

/** The keys as the reader's system writes them: `⌘` for Ctrl on macOS. */
export function keysText(keys: string, mac: boolean): string {
  if (keys === "") return "";
  return mac ? keys.replace(/^Ctrl\+/, "⌘") : keys;
}

/** Each command's keys now: its own from the settings when they are a shortcut, else its default. The
 *  person's choice goes first: a default that they gave to another command, before this one had it
 *  perhaps, is only of that one. */
export function bindings(overrides: Readonly<Record<string, string | undefined>>): ReadonlyMap<CommandId, string> {
  const own = new Map(
    COMMANDS.flatMap(({ id }) => {
      const keys = overrides[id];
      return keys !== undefined && isShortcut(keys) ? [[id, keys] as const] : [];
    }),
  );
  const chosen = new Set(own.values());
  return new Map(COMMANDS.map(({ id, keys }) => [id, own.get(id) ?? (chosen.has(keys) ? "" : keys)]));
}

/** The command a key press runs, if any. */
export function commandFor(keys: string | null, current: ReadonlyMap<CommandId, string>): CommandId | null {
  if (keys === null || keys === "") return null;
  for (const [id, own] of current) if (own === keys) return id;
  return null;
}

/** The command that already has `keys`, other than `id`, or a reserved use: what changing
 *  `id` to `keys` would collide with. */
export function conflictOf(id: CommandId, keys: string, current: ReadonlyMap<CommandId, string>): CommandId | "reserved" | null {
  if (keys === "") return null;
  if (RESERVED.includes(keys)) return "reserved";
  for (const [other, own] of current) if (other !== id && own === keys) return other;
  return null;
}

/** What to save for `id` to have `keys`: `null` when they are its default, which needs no entry.
 *  Only this command's: the file may have others that this version does not know. */
export function ownKeys(id: CommandId, keys: string): string | null {
  return COMMANDS.some((command) => command.id === id && command.keys === keys) ? null : keys;
}

/** The commands whose titles hold every word typed, in the palette's order. */
export function filtered(query: string, titleOf: (id: CommandId) => string): CommandSpec[] {
  const words = query.toLocaleLowerCase().split(/\s+/).filter((word) => word !== "");
  return COMMANDS.filter((command) => {
    const title = titleOf(command.id).toLocaleLowerCase();
    return words.every((word) => title.includes(word));
  });
}

/** The keys in force, as the settings last said: what a button's tooltip names. */
let inForce: ReadonlyMap<CommandId, string> = bindings({});

export function setKeysInForce(current: ReadonlyMap<CommandId, string>): void {
  inForce = current;
}

/** A command's keys now; `""` for none. */
export function keysNow(id: CommandId): string {
  return inForce.get(id) ?? "";
}

/** Whether the reader's system is macOS, where Ctrl is written ⌘. */
export function onMac(): boolean {
  return typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform ?? "");
}

/** A command's keys now, as the reader's system writes them; `""` for none. */
export function shownKeys(id: CommandId): string {
  return keysText(keysNow(id), onMac());
}

/** A command of the request in front, which it carries out itself. */
export type RequestCommand = "send_request" | "cancel_request" | "save_response" | "save_example" | "format_body" | "only_request" | "only_response" | "older_response" | "newer_response" | "choose_environment";

const OF_THE_REQUEST: ReadonlySet<CommandId> = new Set<RequestCommand>([
  "send_request", "cancel_request", "save_response", "save_example", "format_body", "only_request", "only_response", "older_response", "newer_response", "choose_environment",
]);

export function isRequestCommand(id: CommandId): id is RequestCommand {
  return OF_THE_REQUEST.has(id);
}

/** A command of the field that has the focus, about what is written there. */
export type VariableCommand = "show_variable" | "make_variable";

export function isVariableCommand(id: CommandId): id is VariableCommand {
  return id === "show_variable" || id === "make_variable";
}

/** A command of what is selected in the tree of requests. */
export type TreeCommand = "new_folder" | "rename_item" | "duplicate_item" | "move_item" | "move_item_up" | "move_item_down" | "delete_item" | "sort_folder";

export function isTreeCommand(id: CommandId): id is TreeCommand {
  return isInFolder(id) || id === "rename_item" || id === "duplicate_item" || id === "move_item" || id === "move_item_up" || id === "move_item_down" || id === "delete_item";
}

/** The ones that act on the folder that is selected, or that what is selected is in: a whole one of
 *  a team too. */
export function isInFolder(id: CommandId): id is "new_folder" | "sort_folder" {
  return id === "new_folder" || id === "sort_folder";
}

/** The commands that act on the team's folder that what is selected in the tree is in. */
export type TeamCommand = "review_folder" | "stop_trusting" | "close_folder";

export function isTeamCommand(id: CommandId): id is TeamCommand {
  return id === "review_folder" || id === "stop_trusting" || id === "close_folder";
}

/** Which tab of the strip a command goes to, counted from 0; `null` when it is another command. */
export function tabNumber(id: CommandId): number | null {
  const [, number] = /^go_to_tab_(\d)$/.exec(id) ?? [];
  return number === undefined ? null : Number(number) - 1;
}

/** The commands that act on the tabs, or on the one in front: offered only while there is one. */
export function needsTab(id: CommandId): boolean {
  switch (id) {
    case "save_request":
    case "send_request":
    case "cancel_request":
    case "save_response":
    case "save_example":
    case "format_body":
    case "show_variable":
    case "make_variable":
    case "only_request":
    case "only_response":
    case "older_response":
    case "newer_response":
    case "show_request_history":
    case "copy_as_curl":
    case "copy_as_code":
    case "choose_environment":
    case "close_tab":
    case "next_tab":
    case "previous_tab":
    case "duplicate_tab":
    case "pin_tab":
    case "move_tab_right":
    case "move_tab_left":
    case "go_to_tab_1":
    case "go_to_tab_2":
    case "go_to_tab_3":
    case "go_to_tab_4":
    case "go_to_tab_5":
    case "go_to_tab_6":
    case "go_to_tab_7":
    case "go_to_tab_8":
    case "last_tab":
    case "save_all":
      return true;
    case "move_response":
    case "toggle_auto_save":
    case "reopen_tab":
    case "new_request":
    case "paste_curl":
    case "import_postman":
    case "open_folder":
    case "review_folder":
    case "stop_trusting":
    case "close_folder":
    case "new_environment":
    case "edit_environment":
    case "duplicate_environment":
    case "compare_environments":
    case "delete_environment":
    case "show_cookies":
    case "network_profiles":
    case "filter_requests":
    case "new_collection":
    case "new_folder":
    case "rename_item":
    case "duplicate_item":
    case "move_item":
    case "move_item_up":
    case "move_item_down":
    case "delete_item":
    case "sort_folder":
    case "sort_collections":
    case "show_history":
    case "clear_history":
    case "show_agents":
    case "go_to":
    case "search_inside":
    case "command_palette":
    case "toggle_side_panel":
    case "open_settings":
    case "next_region":
    case "previous_region":
    case "full_screen":
      return false;
    default: {
      const unknown: never = id;
      return unknown;
    }
  }
}
