import { useId } from "react";
import { useTranslation } from "react-i18next";
import { commands, type InheritedRedirectsItem } from "../bindings";
import { REDIRECTS, type Redirects } from "../drafts";
import { errorText } from "../errorText";
import type { Times } from "../times";
import { useInherited } from "../useInherited";
import { SendTimes } from "./SendTimes";

const redirectsOf = async (folder: string | null) => (folder === null ? ({ status: "ok", data: null } as const) : commands.inheritedRedirects(folder));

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
  const givenRedirects = useInherited(redirectsOf, folder);
  const givenTimes = useInherited(commands.inheritedTimes, folder);
  // A folder that does not load gives neither: it is told once.
  const failed = [givenRedirects, givenTimes].find((given) => given.kind === "failed");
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
          {redirects === "inherit" && givenRedirects.kind === "known" && <Inherited said={givenRedirects.said} />}
          <p id={`${id}-help`} className="field-help">
            {t("options.redirectsHelp")}
          </p>
        </div>
        <SendTimes times={times} given={givenTimes.kind === "known" ? givenTimes.said : null} onTimes={onTimes} />
        {failed !== undefined && (
          <p className="field-error" role="alert">
            {errorText(t, failed.error)}
          </p>
        )}
      </div>
    </div>
  );
}

/** What the folders of the request say, and which one does. */
function Inherited({ said }: { said: InheritedRedirectsItem | null }) {
  const { t } = useTranslation("shell");
  if (said === null) return <p className="field-help">{t("options.nothingInherited")}</p>;
  return <p className="field-help">{t(said.follow ? "options.inheritedFollow" : "options.inheritedStay", { file: said.file })}</p>;
}
