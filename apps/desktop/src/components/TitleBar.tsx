import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { shownKeys } from "../keymap";
import { platformOf } from "../platform";
import { rovingStop, rovingTarget } from "../roving";
import { Icon } from "./Icons";

const PLATFORM = platformOf(navigator.userAgent);

/** The bar's controls, left to right; the window's own three only where the system's are not. */
type Item = "search" | "minimize" | "maximize" | "close";
const ITEMS: readonly Item[] = ["search", ...(PLATFORM === "macos" ? [] : (["minimize", "maximize", "close"] as const))];

/** The window's own title bar: the window has no system title bar on Windows and Linux, so the
 *  page draws it, with minimise, maximise or restore and close at the right; on macOS the
 *  system's traffic lights stay, laid over its left end. Its search opens the palette. Its empty
 *  space moves the window, and a double click there maximises or restores it. A toolbar with one
 *  tab stop: ← → Home End move within it. */
export function TitleBar({
  blocked,
  onSearch,
  onClose,
}: {
  /** A dialog is open: the search waits, and the window's own controls work. */
  blocked: boolean;
  onSearch: () => void;
  /** The window's close, which asks first as the system's close does. */
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const [maximized, setMaximized] = useState(false);
  const [focused, setFocused] = useState<Item | null>(null);

  // Maximise or restore, as the window is now: it changes by a double click or the system too.
  useEffect(() => {
    if (PLATFORM === "macos") return;
    const current = getCurrentWindow();
    const read = () => void current.isMaximized().then(setMaximized, () => undefined);
    read();
    const listening = current.onResized(read);
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const items = blocked ? ITEMS.filter((item) => item !== "search") : ITEMS;
  const stop = rovingStop(items, focused, null);
  const tabStop = (item: Item) => ({
    tabIndex: item === stop ? 0 : -1,
    "data-item": item,
    onFocus: () => setFocused(item),
  });
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const buttons = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("button[data-item]")].filter((button) => !button.closest("[inert]"));
    const at = buttons.findIndex((button) => button === document.activeElement);
    if (at < 0) return;
    const to = rovingTarget(event.key, at, buttons.length, "horizontal");
    if (to === null) return;
    event.preventDefault();
    buttons[to]?.focus();
  };

  const search = t("titleBar.search");
  const paletteKeys = shownKeys("command_palette");
  const sizeLabel = maximized ? t("titleBar.restore") : t("titleBar.maximize");
  return (
    <div className="title-bar" data-platform={PLATFORM} role="toolbar" aria-label={t("titleBar.label")} onKeyDown={onKeyDown} data-tauri-drag-region>
      <div className="title-bar-start" data-tauri-drag-region />
      <div className="title-bar-middle" inert={blocked} data-tauri-drag-region>
        <button
          type="button"
          className="title-bar-search"
          title={paletteKeys === "" ? search : t("withShortcut", { label: search, shortcut: paletteKeys })}
          {...tabStop("search")}
          onClick={onSearch}
        >
          <Icon name="search" />
          <span className="title-bar-search-text">{search}</span>
          {paletteKeys !== "" && <kbd className="title-bar-keys">{paletteKeys}</kbd>}
        </button>
      </div>
      <div className="title-bar-end" data-tauri-drag-region>
        {PLATFORM !== "macos" && (
          <div className="window-controls">
            <button
              type="button"
              className="window-control"
              aria-label={t("titleBar.minimize")}
              title={t("titleBar.minimize")}
              {...tabStop("minimize")}
              onClick={() => void getCurrentWindow().minimize()}
            >
              <Icon name="windowMinimize" />
            </button>
            <button
              type="button"
              className="window-control"
              aria-label={sizeLabel}
              title={sizeLabel}
              {...tabStop("maximize")}
              onClick={() => void getCurrentWindow().toggleMaximize()}
            >
              <Icon name={maximized ? "windowRestore" : "windowMaximize"} />
            </button>
            <button
              type="button"
              className="window-control window-control-close"
              aria-label={t("titleBar.close")}
              title={t("titleBar.close")}
              {...tabStop("close")}
              onClick={onClose}
            >
              <Icon name="close" />
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
