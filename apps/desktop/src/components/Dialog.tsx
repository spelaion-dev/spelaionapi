import { type KeyboardEvent, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Icon } from "./Icons";

/** A modal dialog (docs/ui-guidelines.md, "Dialogs and confirmations"; SpelaionDB's ADR-100,
 *  point 4). It is not the browser's own modal, which would block the title bar too, and with it
 *  moving, minimising and closing the window: `App` makes the regions under the bar inert, and
 *  the backdrop covers them. Escape is `onCancel`, wherever the focus is. Every dialog has the same frame: a header with the title (`--text-lg`), an
 *  optional muted sentence and a close button that does what Escape does; the body; and its
 *  `.dialog-actions` drawn as the footer bar under a `--line`. The element marked
 *  `data-autofocus` gets the focus when it opens (the safe choice of a destructive
 *  confirmation), else its first field: the close button comes last in the DOM, drawn at the top
 *  right, so it is never the first. With `closeLabel` it is a panel, as Settings is: a header
 *  with the title and its own close button, and its content edge to edge. The texts arrive
 *  translated. */
export function Dialog({
  title,
  description,
  size,
  closeLabel,
  onCancel,
  onKeyDown,
  children,
}: {
  title: string;
  /** One muted sentence under the title, when the dialog has one. */
  description?: string;
  size: "sm" | "md" | "lg";
  closeLabel?: string;
  onCancel: () => void;
  onKeyDown?: (event: KeyboardEvent<HTMLDialogElement>) => void;
  children: ReactNode;
}) {
  const { t } = useTranslation("shell");
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const descriptionId = useId();
  const [before] = useState(focusedBefore);
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (!dialog.open) dialog.show();
    gaveUp.set(dialog, before);
    dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      dialog.close();
      restoreFocus(before);
    };
  }, [before]);
  const cancel = useRef(onCancel);
  cancel.current = onCancel;
  useEffect(() => {
    // A field that uses Escape itself stops it before it gets here.
    const onEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      event.preventDefault();
      cancel.current();
    };
    document.addEventListener("keydown", onEscape);
    return () => document.removeEventListener("keydown", onEscape);
  }, []);
  const sizeClass = size === "sm" ? "dialog-sm" : size === "md" ? "dialog-md" : "dialog-lg";
  const close = t("dialog.close");
  return (
    <>
      {/* A press on it leaves the focus where it is, in the dialog. */}
      <div className="dialog-backdrop" onMouseDown={(event) => event.preventDefault()} />
      <dialog
        ref={ref}
        className={closeLabel ? `dialog dialog-panel ${sizeClass}` : `dialog dialog-frame ${sizeClass}`}
        aria-labelledby={titleId}
        aria-describedby={description ? descriptionId : undefined}
        onKeyDown={onKeyDown}
      >
        {closeLabel ? (
          <>
            <div className="dialog-header">
              <h2 id={titleId} className="dialog-title">
                {title}
              </h2>
              <button type="button" className="icon-button" aria-label={closeLabel} title={closeLabel} onClick={onCancel}>
                <Icon name="close" />
              </button>
            </div>
            {children}
          </>
        ) : (
          <>
            <div className="dialog-head">
              <h2 id={titleId} className="dialog-title">
                {title}
              </h2>
              {description && (
                <p id={descriptionId} className="dialog-description">
                  {description}
                </p>
              )}
            </div>
            <div className="dialog-body">{children}</div>
            <button type="button" className="icon-button dialog-close" aria-label={close} title={close} onClick={onCancel}>
              <Icon name="close" />
            </button>
          </>
        )}
      </dialog>
    </>
  );
}

/** What gave up the focus to each dialog open. */
const gaveUp = new WeakMap<Element, Element | null>();

/** What has the focus as a dialog opens, to give it back: the editor, the button that opened it.
 *  Read while rendering, because the rest of the page is inert once the dialog is there. A dialog
 *  that takes another's place gives it back to what the first one took it from. */
function focusedBefore(): Element | null {
  const active = document.activeElement;
  const dialog = active?.closest("dialog");
  return dialog ? (gaveUp.get(dialog) ?? null) : active;
}

/** Gives the focus back to `before` once a dialog has gone, when nothing else took it: a command
 *  the dialog ran may have focused something on purpose (the filter, another dialog). */
function restoreFocus(before: Element | null) {
  const now = document.activeElement;
  const lost = now === null || now === document.body || !now.isConnected;
  if (lost && before instanceof HTMLElement && before.isConnected) before.focus();
}
