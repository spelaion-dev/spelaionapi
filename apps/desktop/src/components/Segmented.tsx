import { useRef } from "react";

/** A choice among a few exclusive options, as SpelaionDB draws it (its ADR-099, ADR-100 point
 *  4): a track on the window's surface, the chosen option on --panel lifted by
 *  --shadow-segment. It is the app's one segmented control (docs/ui-guidelines.md,
 *  "Components"). It is a radio group: only the chosen option is in the Tab order, and the
 *  arrow keys (Home and End too) move the choice, as native radios do. */
export function Segmented<T extends string>({
  label,
  value,
  options,
  onChange,
  describedBy,
  className,
}: {
  /** The group's accessible name: the visible label beside it, when there is one. */
  label: string;
  value: T;
  options: readonly (readonly [T, string])[];
  onChange: (value: T) => void;
  /** The id of the help text under it. */
  describedBy?: string | undefined;
  /** A class besides `segment-control` (a page's sections). */
  className?: string | undefined;
}) {
  const group = useRef<HTMLDivElement>(null);
  const chosen = options.findIndex(([option]) => option === value);

  const move = (to: number) => {
    const option = options[(to + options.length) % options.length];
    if (!option) return;
    onChange(option[0]);
    // The radio of the new choice takes the focus, as with native radios.
    group.current?.querySelector<HTMLButtonElement>(`[data-value="${CSS.escape(option[0])}"]`)?.focus();
  };

  return (
    <div
      ref={group}
      className={className ? `segment-control ${className}` : "segment-control"}
      role="radiogroup"
      aria-label={label}
      aria-describedby={describedBy}
      onKeyDown={(event) => {
        const at = chosen < 0 ? 0 : chosen;
        switch (event.key) {
          case "ArrowRight":
          case "ArrowDown":
            event.preventDefault();
            move(at + 1);
            break;
          case "ArrowLeft":
          case "ArrowUp":
            event.preventDefault();
            move(at - 1);
            break;
          case "Home":
            event.preventDefault();
            move(0);
            break;
          case "End":
            event.preventDefault();
            move(options.length - 1);
            break;
        }
      }}
    >
      {options.map(([option, text], index) => {
        const checked = option === value;
        return (
          <button
            key={option}
            type="button"
            role="radio"
            aria-checked={checked}
            data-value={option}
            className="segment"
            tabIndex={checked || (chosen < 0 && index === 0) ? 0 : -1}
            onClick={() => onChange(option)}
          >
            {text}
          </button>
        );
      })}
    </div>
  );
}
