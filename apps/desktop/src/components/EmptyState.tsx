import { Icon, type IconName } from "./Icons";

/** Centered in its region: an optional icon, a one-line title, one sentence and at most one
 *  primary action (docs/ui-guidelines.md, "Empty states"). The texts arrive translated. */
export function EmptyState({
  icon,
  title,
  text,
  action,
}: {
  icon?: IconName;
  title: string;
  text: string;
  action?: { label: string; onClick: () => void };
}) {
  return (
    <div className="empty">
      {icon && <Icon name={icon} size="xl" />}
      <p className="empty-title">{title}</p>
      <p className="empty-text">{text}</p>
      {action && (
        <button type="button" className="button button-primary button-lg" onClick={action.onClick}>
          {action.label}
        </button>
      )}
    </div>
  );
}
