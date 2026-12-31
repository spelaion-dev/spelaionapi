import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { commands, type SettingsState_Serialize as SettingsState } from "./bindings";
import { chooseCodeFont } from "./codeFont";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { applyLanguage } from "./i18n";
import "./styles.css";
import { followTheme } from "./theme";

// What a browser does and an app must not. WebKitGTK (Linux) opens the browser's own menu
// (Back, Reload, Inspect…) on a right click where the app has none; selected text and what is
// being written keep it, for copying and pasting. And reloading the page would lose what is
// written in the tabs. Development builds keep both. The keys are heard here after the app's own
// (`App` hears them on the document, before the window): a command may have F5 or Ctrl+R.
if (!import.meta.env.DEV) {
  window.addEventListener("contextmenu", (event) => {
    if (event.defaultPrevented || window.getSelection()?.toString()) return;
    if (event.target instanceof Element && event.target.closest("input, textarea, [contenteditable='true']")) return;
    event.preventDefault();
  });
  window.addEventListener("keydown", (event) => {
    if (event.key === "F5" || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r")) event.preventDefault();
  });
}

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");

// The settings are read before the first render, so the window never flashes the wrong theme,
// side or language. Without a personal folder the defaults apply, and Settings says why. And the
// tabs that were open are there from the first one: none is kept before they are back.
void Promise.all([commands.getSettings(), commands.restoreTabs()]).then(([result, open]) => {
  const initial: SettingsState | null = result.status === "ok" ? result.data : null;
  followTheme(initial?.settings.theme ?? "system");
  chooseCodeFont(initial?.settings.editorFont ?? "");
  applyLanguage(initial?.settings.language ?? "system");
  createRoot(root).render(
    <StrictMode>
      <ErrorBoundary keeps={open.status === "ok" && open.data !== null}>
        <App initial={initial} open={open} />
      </ErrorBoundary>
    </StrictMode>,
  );
});
