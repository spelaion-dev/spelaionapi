import { type ReactNode, useId } from "react";
import { useTranslation } from "react-i18next";
import { commands, type InheritedHttpItem, type InheritedMostItem_Serialize as InheritedMostItem, type InheritedYesItem } from "../bindings";
import { errorText } from "../errorText";
import { CHOICES, type How, HTTP_CHOICES, isNoNumberOfRedirects, REDIRECTS, type YesOrNo } from "../how";
import type { Times } from "../times";
import { useInherited } from "../useInherited";
import { NumberField } from "./NumberField";
import { SendTimes } from "./SendTimes";

/** How a request is sent, besides what it has. What each folder says is told by the core. */
export function OptionsSection({ how, times, folder, onHow, onTimes }: { how: How; times: Times; folder: string | null; onHow: (change: Partial<How>) => void; onTimes: (times: Times) => void }) {
  const { t } = useTranslation("shell");
  const givenHow = useInherited(commands.inheritedHow, folder);
  const givenTimes = useInherited(commands.inheritedTimes, folder);
  // A folder that does not load gives neither: it is told once.
  const failed = [givenHow, givenTimes].find((given) => given.kind === "failed");
  const given = givenHow.kind === "known" ? givenHow.said : null;
  /** One that is done or not. */
  const yesOrNo = (which: YesOrNo, help?: string) => (
    <ChoiceField
      label={t(`options.${which}.label`)}
      help={help}
      value={how[which]}
      options={CHOICES.map((one) => [one, one === "inherit" ? t("options.inherit") : t(`options.${which}.${one}`)])}
      given={given === null ? null : <GivenYes which={which} given={given[which]} />}
      onChange={(choice) => onHow({ [which]: choice })}
    />
  );
  return (
    <div className="request-section">
      <div className="form request-auth">
        {yesOrNo("followRedirects", t("options.redirectsHelp"))}
        <NumberField
          label={t("options.maxRedirects.label")}
          text={how.maxRedirects}
          problem={isNoNumberOfRedirects(how.maxRedirects) ? t("options.maxRedirects.wrong", REDIRECTS) : null}
          given={given === null ? null : <GivenMost given={given.maxRedirects} />}
          onText={(maxRedirects) => onHow({ maxRedirects })}
        />
        <SendTimes times={times} given={givenTimes.kind === "known" ? givenTimes.said : null} onTimes={onTimes} />
        <ChoiceField
          label={t("options.httpVersion.label")}
          value={how.httpVersion}
          options={HTTP_CHOICES.map((one) => [one, one === "inherit" ? t("options.inherit") : t(`options.httpVersion.${one}`)])}
          given={given === null ? null : <GivenHttp given={given.httpVersion} />}
          onChange={(httpVersion) => onHow({ httpVersion })}
        />
        {yesOrNo("sendCookies")}
        {yesOrNo("acceptCookies")}
        {failed !== undefined && (
          <p className="field-error" role="alert">
            {errorText(t, failed.error)}
          </p>
        )}
      </div>
    </div>
  );
}

/** One of a few ways, or what its folder says: `given`, once it is known. */
function ChoiceField<Value extends string>({
  label,
  help,
  value,
  options,
  given,
  onChange,
}: {
  label: string;
  help?: string | undefined;
  value: Value | "inherit";
  options: readonly (readonly [Value | "inherit", string])[];
  given: ReactNode;
  onChange: (value: Value | "inherit") => void;
}) {
  const id = useId();
  const isGiven = value === "inherit" && given !== null;
  const says = [isGiven ? `${id}-given` : null, help === undefined ? null : `${id}-help`].filter((one) => one !== null).join(" ");
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <select id={id} className="input" aria-describedby={says === "" ? undefined : says} value={value} onChange={(event) => onChange(event.target.value as Value | "inherit")}>
        {options.map(([one, text]) => (
          <option key={one} value={one}>
            {text}
          </option>
        ))}
      </select>
      {isGiven && (
        <p id={`${id}-given`} className="field-help">
          {given}
        </p>
      )}
      {help !== undefined && (
        <p id={`${id}-help`} className="field-help">
          {help}
        </p>
      )}
    </div>
  );
}

/** What the folders of the request say, and which one does. */
function GivenYes({ which, given }: { which: YesOrNo; given: InheritedYesItem | null }) {
  const { t } = useTranslation("shell");
  return given === null ? t(`options.${which}.usual`) : t(`options.${which}.${given.yes ? "givenYes" : "givenNo"}`, { file: given.file });
}

function GivenHttp({ given }: { given: InheritedHttpItem | null }) {
  const { t } = useTranslation("shell");
  return given === null ? t("options.httpVersion.usual") : t("options.httpVersion.given", { version: t(`options.httpVersion.${given.version}`), file: given.file });
}

function GivenMost({ given: { most, file } }: { given: InheritedMostItem }) {
  const { t } = useTranslation("shell");
  return file === null ? t("options.maxRedirects.usual", { most }) : t("options.maxRedirects.given", { most, file });
}
