import { type ReactNode, useId } from "react";
import { Icon } from "./Icons";

/** A number that is typed, or what its folder says. `problem` is why what is typed is none, and
 *  `given` what it is when nothing is, once it is known. */
export function NumberField({ label, text, problem, given, onText }: { label: string; text: string; problem: string | null; given: ReactNode; onText: (text: string) => void }) {
  const id = useId();
  const isWrong = problem !== null;
  const isGiven = text.trim() === "" && given !== null;
  return (
    <div className="field settings-number">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className="input input-number"
        inputMode="numeric"
        autoComplete="off"
        value={text}
        aria-invalid={isWrong}
        aria-describedby={isWrong || isGiven ? `${id}-says` : undefined}
        onChange={(event) => onText(event.target.value)}
      />
      {isWrong && (
        <p id={`${id}-says`} className="field-error" role="alert">
          <Icon name="error" />
          <span>{problem}</span>
        </p>
      )}
      {isGiven && (
        <p id={`${id}-says`} className="field-help">
          {given}
        </p>
      )}
    </div>
  );
}
