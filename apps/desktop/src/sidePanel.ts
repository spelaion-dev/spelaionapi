// What the side panel shows: a state of the page only, so a discriminated union (AGENTS.md).

export type SidePanel = { readonly kind: "requests" } | { readonly kind: "history" } | { readonly kind: "agents" } | { readonly kind: "hidden" };

/** A view the activity bar has a button for. */
export type View = "requests" | "history" | "agents";

export const REQUESTS: SidePanel = { kind: "requests" };
export const HISTORY: SidePanel = { kind: "history" };
export const AGENTS: SidePanel = { kind: "agents" };
export const HIDDEN: SidePanel = { kind: "hidden" };

/** Ctrl+B: hides the panel, or brings back the requests. */
export function toggled(panel: SidePanel): SidePanel {
  switch (panel.kind) {
    case "requests":
    case "history":
    case "agents":
      return HIDDEN;
    case "hidden":
      return REQUESTS;
    default: {
      const unknown: never = panel;
      return unknown;
    }
  }
}

/** A view's button pressed: that view, or the panel hidden when it was the one shown. */
export function pressed(panel: SidePanel, view: View): SidePanel {
  if (panel.kind === view) return HIDDEN;
  switch (view) {
    case "requests":
      return REQUESTS;
    case "history":
      return HISTORY;
    case "agents":
      return AGENTS;
    default: {
      const unknown: never = view;
      return unknown;
    }
  }
}
