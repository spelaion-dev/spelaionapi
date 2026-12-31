import { useTranslation } from "react-i18next";
import type { InheritedTimeItem_Serialize as InheritedTimeItem, InheritedTimesItem_Serialize as InheritedTimesItem } from "../bindings";
import { isNoTime, SEND_TIMES, type Times } from "../times";
import { NumberField } from "./NumberField";

/** How long a send may take. `given` is what it is when the request does not say it, once it is
 *  known: the core says it. */
export function SendTimes({ times, given, onTimes }: { times: Times; given: InheritedTimesItem | null; onTimes: (times: Times) => void }) {
  const { t } = useTranslation("shell");
  return SEND_TIMES.map((which) => (
    <NumberField
      key={which}
      label={t(`options.times.${which}`)}
      text={times[which]}
      problem={isNoTime(times[which]) ? t("options.noTime") : null}
      given={given === null ? null : <Given given={given[which]} />}
      onText={(text) => onTimes({ ...times, [which]: text })}
    />
  ));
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
