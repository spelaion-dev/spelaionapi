import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError_Serialize as CommandError, commands, type InheritedTimeItem_Serialize as InheritedTimeItem, type InheritedTimesItem_Serialize as InheritedTimesItem } from "../bindings";
import { errorText } from "../errorText";
import { isNoTime, SEND_TIMES, type SendTime, type Times } from "../times";
import { Icon } from "./Icons";

type Said = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly said: InheritedTimesItem };

/** How long a send may take. What it is when the request does not say it is told by the core. */
export function SendTimes({ times, folder, onTimes }: { times: Times; folder: string | null; onTimes: (times: Times) => void }) {
  const { t } = useTranslation("shell");
  const [said, setSaid] = useState<Said>({ kind: "asking" });
  useEffect(() => {
    let isLast = true;
    void commands.inheritedTimes(folder).then((result) => {
      if (isLast) setSaid(result.status === "ok" ? { kind: "known", said: result.data } : { kind: "failed", error: result.error });
    });
    return () => {
      isLast = false;
    };
  }, [folder]);
  return (
    <>
      {SEND_TIMES.map((which) => (
        <TimeField key={which} which={which} text={times[which]} given={said.kind === "known" ? said.said[which] : null} onText={(text) => onTimes({ ...times, [which]: text })} />
      ))}
      {said.kind === "failed" && (
        <p className="field-error" role="alert">
          {errorText(t, said.error)}
        </p>
      )}
    </>
  );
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
