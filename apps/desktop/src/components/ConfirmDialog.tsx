import { Dialog } from "./Dialog";

/** Asks before something that cannot be undone. The focus starts on the safe choice, which
 *  Escape takes too. The texts arrive translated. */
export function ConfirmDialog({
  title,
  text,
  confirm,
  cancel,
  other,
  onConfirm,
  onCancel,
}: {
  title: string;
  text: string;
  confirm: string;
  cancel: string;
  /** What loses nothing and goes on, when there is such a thing. */
  other?: { readonly label: string; readonly onSelect: () => void } | undefined;
  onConfirm: () => void;
  onCancel: () => void;
}) {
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
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {cancel}
        </button>
        {other && (
          <button type="button" className="button" onClick={other.onSelect}>
            {other.label}
          </button>
        )}
        <button type="button" className="button button-danger" onClick={onConfirm}>
          {confirm}
        </button>
      </div>
    </Dialog>
  );
}
