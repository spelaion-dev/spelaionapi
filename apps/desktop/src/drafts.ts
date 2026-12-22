// The open tabs: requests being written that no file has yet. A draft lives in the page, since
// it is what the person types; a response's body never does (AGENTS.md).

/** What is written in a request's tab, as typed. */
export type Written = {
  readonly method: string;
  readonly address: string;
  /** JSON; empty is no body. */
  readonly body: string;
};

export type Draft = Written & {
  readonly id: number;
  /** The number in its name, "New request 2": the lowest free one when it was opened. */
  readonly number: number;
};

/** The methods the page offers. */
export const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] as const;

export type Tabs = {
  readonly tabs: readonly Draft[];
  /** The tab in front; `null` only while there is none. */
  readonly active: number | null;
  readonly nextId: number;
};

export const NO_TABS: Tabs = { tabs: [], active: null, nextId: 1 };

/** A new draft, in front, at the end of the strip. */
export function opened(tabs: Tabs): Tabs {
  const taken = new Set(tabs.tabs.map((tab) => tab.number));
  let number = 1;
  while (taken.has(number)) number += 1;
  const id = tabs.nextId;
  return { tabs: [...tabs.tabs, { id, number, method: METHODS[0], address: "", body: "" }], active: id, nextId: id + 1 };
}

export function activated(tabs: Tabs, id: number): Tabs {
  return tabs.tabs.some((tab) => tab.id === id) ? { ...tabs, active: id } : tabs;
}

/** With what was just written in tab `id`. */
export function edited(tabs: Tabs, id: number, change: Partial<Written>): Tabs {
  return { ...tabs, tabs: tabs.tabs.map((tab) => (tab.id === id ? { ...tab, ...change } : tab)) };
}

/** Without the tabs `ids`; when the one in front goes, the next one after it takes its place,
 *  or the last. */
export function closed(tabs: Tabs, ids: readonly number[]): Tabs {
  const gone = new Set(ids);
  const left = tabs.tabs.filter((tab) => !gone.has(tab.id));
  if (tabs.active === null || !gone.has(tabs.active)) return { ...tabs, tabs: left };
  const at = tabs.tabs.findIndex((tab) => tab.id === tabs.active);
  const after = tabs.tabs.slice(at).find((tab) => !gone.has(tab.id));
  return { ...tabs, tabs: left, active: (after ?? left[left.length - 1])?.id ?? null };
}

/** Tab `id` moved to position `to` (counted after it is taken out). */
export function moved(tabs: Tabs, id: number, to: number): Tabs {
  const tab = tabs.tabs.find((one) => one.id === id);
  if (tab === undefined) return tabs;
  const rest = tabs.tabs.filter((one) => one.id !== id);
  const at = Math.max(0, Math.min(to, rest.length));
  return { ...tabs, tabs: [...rest.slice(0, at), tab, ...rest.slice(at)] };
}

/** The tab after or before the one in front, going round. */
export function cycled(tabs: Tabs, step: 1 | -1): Tabs {
  const at = tabs.tabs.findIndex((tab) => tab.id === tabs.active);
  if (at < 0) return tabs;
  const next = tabs.tabs[(at + step + tabs.tabs.length) % tabs.tabs.length];
  return next ? { ...tabs, active: next.id } : tabs;
}

/** The tabs among `ids` whose text closing would lose: closing them asks first. */
export function unsaved(tabs: Tabs, ids: readonly number[]): readonly Draft[] {
  return tabs.tabs.filter((tab) => ids.includes(tab.id) && (tab.address !== "" || tab.body !== ""));
}
