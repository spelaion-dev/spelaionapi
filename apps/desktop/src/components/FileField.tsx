import { useTranslation } from "react-i18next";
import { Icon } from "./Icons";
import { VariableField } from "./VariableField";

/** The name of a file, that can be written or chosen in the system's own dialog. */
export function FileField({
  label,
  choose,
  button,
  value,
  inTable = false,
  takesVariables = false,
  describedBy,
  onChange,
  onChoose,
}: {
  label: string;
  /** What its button says to who hears the page: what is on it, if anything is, and which file it is
   *  for. Who speaks to the computer says what they see. */
  choose: string;
  /** What is on it, when it is not a file that is chosen. */
  button?: string;
  value: string;
  inTable?: boolean;
  /** Whether it is of a request, whose files can be named with variables. */
  takesVariables?: boolean;
  describedBy?: string;
  onChange: (file: string) => void;
  onChoose: () => void;
}) {
  const { t } = useTranslation("shell");
  const className = inTable ? "rows-field" : "input file-field-name";
  return (
    <div className="file-field">
      {takesVariables ? (
        <VariableField className={className} aria-label={label} aria-describedby={describedBy} called="file" value={value} onChange={onChange} />
      ) : (
        <input type="text" className={className} aria-label={label} aria-describedby={describedBy} spellCheck={false} autoComplete="off" value={value} onChange={(event) => onChange(event.target.value)} />
      )}
      {inTable ? (
        <button type="button" className="icon-button" aria-label={choose} title={t("request.chooseFile")} onClick={onChoose}>
          <Icon name="chooseFile" />
        </button>
      ) : (
        <button type="button" className="button" aria-label={button === undefined ? choose : undefined} onClick={onChoose}>
          {button ?? t("request.chooseFile")}
        </button>
      )}
    </div>
  );
}
