import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type KeptProblemItem_Serialize as KeptProblemItem } from "../bindings";
import { keptProblemText } from "../errorText";

/** Says, once for each environment that is chosen, that what was kept of its cookies is not there:
 *  who has no session any more would not know why. */
export function CookiesNotice({ environment, name }: { environment: string; name: string }) {
  const { t } = useTranslation("shell");
  const told = useRef(new Set<string>());
  const [problem, setProblem] = useState<KeptProblemItem | null>(null);
  useEffect(() => {
    setProblem(null);
    let isThere = true;
    void commands.cookiesKept(environment).then((result) => {
      // What cannot be known here is said when its cookies are opened.
      if (!isThere || result.status === "error" || result.data.problem === null || told.current.has(environment)) return;
      told.current.add(environment);
      setProblem(result.data.problem);
    });
    return () => {
      isThere = false;
    };
  }, [environment]);
  if (problem === null) return null;
  return (
    <div className="update-notice" role="status">
      <span className="update-notice-text">{t("cookies.keptOf", { name, problem: keptProblemText(t, problem) })}</span>
      <button type="button" className="button" onClick={() => setProblem(null)}>
        {t("dialog.close")}
      </button>
    </div>
  );
}
