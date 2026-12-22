import { type KeyboardEvent, type ReactNode, useEffect, useId, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Icon } from "./Icons";

/** A modal dialog (docs/ui-guidelines.md, "Dialogs and confirmations"; SpelaionDB's ADR-100,
 *  point 4): the native `<dialog>`, which keeps the focus inside it and closes on Escape, here as
 *  `onCancel`. Every dialog has the same frame: a header with the title (`--text-lg`), an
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
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    // What had the focus before: the editor, the button that opened it. React removes the
    // dialog before this effect's cleanup runs, so the browser cannot give the focus back
    // itself, and it would be left on the page's body.
    const before = document.activeElement;
    if (!dialog.open) dialog.showModal();
    dialog.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      dialog.close();
      restoreFocus(before);
    };
  }, []);
  const sizeClass = size === "sm" ? "dialog-sm" : size === "md" ? "dialog-md" : "dialog-lg";
  const close = t("dialog.close");
  return (
    <dialog
      ref={ref}
      className={closeLabel ? `dialog dialog-panel ${sizeClass}` : `dialog dialog-frame ${sizeClass}`}
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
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
  );
}

/** Gives the focus back to `before` once a dialog has gone, when nothing else took it: a command
 *  the dialog ran may have focused something on purpose (the filter, another dialog). */
function restoreFocus(before: Element | null) {
  const now = document.activeElement;
  const lost = now === null || now === document.body || !now.isConnected;
  if (lost && before instanceof HTMLElement && before.isConnected) before.focus();
}
