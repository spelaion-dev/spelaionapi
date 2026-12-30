import { useId } from "react";
import { useTranslation } from "react-i18next";
import type { InheritedTimeItem_Serialize as InheritedTimeItem, InheritedTimesItem_Serialize as InheritedTimesItem } from "../bindings";
import { isNoTime, SEND_TIMES, type SendTime, type Times } from "../times";
import { Icon } from "./Icons";

/** How long a send may take. `given` is what it is when the request does not say it, once it is
 *  known: the core says it. */
export function SendTimes({ times, given, onTimes }: { times: Times; given: InheritedTimesItem | null; onTimes: (times: Times) => void }) {
  return SEND_TIMES.map((which) => (
    <TimeField key={which} which={which} text={times[which]} given={given?.[which] ?? null} onText={(text) => onTimes({ ...times, [which]: text })} />
  ));
}

/** One of the times. `given` is what it is when nothing is typed, once it is known. */
function TimeField({ which, text, given, onText }: { which: SendTime; text: string; given: InheritedTimeItem | null; onText: (text: string) => void }) {
  const { t } = useTranslation("shell");
  const id = useId();
  const isWrong = isNoTime(text);
  const isGiven = text.trim() === "" && given !== null;
  return (
    <div className="field settings-number">
      <label htmlFor={id}>{t(`options.times.${which}`)}</label>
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
          <span>{t("options.noTime")}</span>
        </p>
      )}
      {isGiven && (
        <p id={`${id}-says`} className="field-help">
          <Given given={given} />
        </p>
      )}
    </div>
  );
}

function Given({ given }: { given: InheritedTimeItem }) {
  const { t } = useTranslation("shell");
  switch (given.kind) {
    case "given":
      return t("options.timeInherited", { seconds: given.seconds, file: given.file });
    case "usual":
      return given.seconds === null ? t("options.noLimit") : t("options.usualTime", { seconds: given.seconds });
    default: {
      const unknown: never = given;
      return unknown;
    }
  }
}
