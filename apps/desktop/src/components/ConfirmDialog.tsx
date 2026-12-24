import { useState } from "react";
import { Dialog } from "./Dialog";

/** How long an `unhurried` one is there before it takes a yes. */
const UNREAD_MS = 600;

/** Asks before something that cannot be undone. The focus starts on the safe choice, which
 *  Escape takes too. The texts arrive translated. */
export function ConfirmDialog({
  title,
  text,
  exact,
  confirm,
  cancel,
  other,
  unhurried = false,
  onConfirm,
  onCancel,
}: {
  title: string;
  text: string;
  /** What has to be compared letter by letter. */
  exact?: string;
  confirm: string;
  cancel: string;
  /** What loses nothing and goes on, when there is such a thing. */
  other?: { readonly label: string; readonly onSelect: () => void } | undefined;
  /** Another like it may have been just here: the second click of a double one is not a yes. */
  unhurried?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const [shownAt] = useState(() => performance.now());
  const accept = () => {
    if (!unhurried || performance.now() - shownAt >= UNREAD_MS) onConfirm();
  };
  return (
    <Dialog
      title={title}
      size="sm"
      onCancel={onCancel}
      onKeyDown={(event) => {
        // The Enter that is still held since before it opened answers nothing.
        if (event.key === "Enter" && event.repeat) event.preventDefault();
      }}
    >
      <p className="dialog-text">{text}</p>
      {exact !== undefined && <p className="dialog-exact">{exact}</p>}
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {cancel}
        </button>
        {other && (
          <button type="button" className="button" onClick={other.onSelect}>
            {other.label}
          </button>
        )}
        <button type="button" className="button button-danger" onClick={accept}>
          {confirm}
        </button>
      </div>
    </Dialog>
  );
}
