import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError_Serialize as CommandError, commands, type InheritedRedirectsItem } from "../bindings";
import { REDIRECTS, type Redirects } from "../drafts";
import { errorText } from "../errorText";
import type { Times } from "../times";
import { SendTimes } from "./SendTimes";

/** How a request is sent, besides what it has. What each folder says is told by the core. */
export function OptionsSection({
  redirects,
  times,
  folder,
  onRedirects,
  onTimes,
}: {
  redirects: Redirects;
  times: Times;
  folder: string | null;
  onRedirects: (redirects: Redirects) => void;
  onTimes: (times: Times) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  return (
    <div className="request-section">
      <div className="form request-auth">
        <div className="field">
          <label htmlFor={id}>{t("options.redirects")}</label>
          <select id={id} className="input" aria-describedby={`${id}-help`} value={redirects} onChange={(event) => onRedirects(event.target.value as Redirects)}>
            {REDIRECTS.map((one) => (
              <option key={one} value={one}>
                {t(`options.redirectKinds.${one}`)}
              </option>
            ))}
          </select>
          {redirects === "inherit" && <Inherited folder={folder} />}
          <p id={`${id}-help`} className="field-help">
            {t("options.redirectsHelp")}
          </p>
        </div>
        <SendTimes times={times} folder={folder} onTimes={onTimes} />
      </div>
    </div>
  );
}

type Said = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly said: InheritedRedirectsItem | null };

/** What the folders of the request say, and which one does. */
function Inherited({ folder }: { folder: string | null }) {
  const { t } = useTranslation("shell");
  const [said, setSaid] = useState<Said>({ kind: "asking" });
  useEffect(() => {
    if (folder === null) return setSaid({ kind: "known", said: null });
    let isLast = true;
    void commands.inheritedRedirects(folder).then((result) => {
      if (isLast) setSaid(result.status === "ok" ? { kind: "known", said: result.data } : { kind: "failed", error: result.error });
    });
    return () => {
      isLast = false;
    };
  }, [folder]);
  switch (said.kind) {
    case "asking":
      return null;
    case "failed":
      return (
        <p className="field-error" role="alert">
          {errorText(t, said.error)}
        </p>
      );
    case "known":
      if (said.said === null) return <p className="field-help">{t("options.nothingInherited")}</p>;
      return <p className="field-help">{t(said.said.follow ? "options.inheritedFollow" : "options.inheritedStay", { file: said.said.file })}</p>;
    default: {
      const unknown: never = said;
      return unknown;
    }
  }
}
