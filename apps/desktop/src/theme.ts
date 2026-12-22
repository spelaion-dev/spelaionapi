// The theme: `data-theme` on <html> selects the token block of `styles.css`. It follows the
// system's unless the settings choose light or dark, and changes when the system's
// theme does while it follows it.
import type { ThemeItem } from "./bindings";

export type Theme = "light" | "dark";

const darkScheme = window.matchMedia("(prefers-color-scheme: dark)");
let choice: ThemeItem = "system";

/** The theme drawn for a choice, the system's being `systemDark`. */
export function themeFor(choice: ThemeItem, systemDark: boolean): Theme {
  switch (choice) {
    case "system":
      return systemDark ? "dark" : "light";
    case "light":
    case "dark":
      return choice;
    default: {
      const unknown: never = choice;
      return unknown;
    }
  }
}

function draw(): void {
  document.documentElement.dataset.theme = themeFor(choice, darkScheme.matches);
}

/** Draws the chosen theme now, and again whenever the system's changes. Called once at start. */
export function followTheme(initial: ThemeItem): void {
  choice = initial;
  draw();
  darkScheme.addEventListener("change", draw);
}

/** Draws another choice: the settings changed. */
export function chooseTheme(next: ThemeItem): void {
  choice = next;
  draw();
}
