import { type RefObject, useState } from "react";
import { useTranslation } from "react-i18next";
import type { EnvironmentItem_Serialize as EnvironmentItem, EnvironmentTypeItem_Serialize as EnvironmentTypeItem } from "../bindings";
import { typeName } from "../environmentTexts";
import { fileProblemText } from "../errorText";
import { shownKeys } from "../keymap";
import { canCompare } from "../environmentView";
import type { Environments } from "../useEnvironments";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";

/** What the picker asks of the app. */
export type EnvironmentActions = {
  readonly choose: (id: string | null) => void;
  readonly create: () => void;
  readonly edit: (id: string) => void;
  readonly duplicate: (id: string) => void;
  /** Shows several beside each other. */
  readonly compare: () => void;
  /** Shows the cookies of the one that is chosen. */
  readonly cookies: () => void;
  readonly networkProfiles: () => void;
};

const asks = (type: EnvironmentTypeItem) => type.asksBeforeEverySend || type.asksBeforeChanges;

/** An environment's type, by its name and its color; and whether it asks before a send. */
export function TypeBadge({ environment: { type, label } }: { environment: EnvironmentItem }) {
  const { t } = useTranslation("shell");
  if (type === null && label === null) return null;
  return (
    <span className="environment-type" data-tone={type?.tone ?? "neutral"}>
      {type !== null && asks(type) && <Icon name="guarded" />}
      {type === null ? label : typeName(t, type)}
    </span>
  );
}

/** That anybody can be the server, wherever a send or its environment is shown. */
export function UnverifiedMark() {
  const { t } = useTranslation("shell");
  return (
    <span className="environment-type unverified-mark" data-tone="red" title={t("unverified.why")}>
      <Icon name="error" />
      {t("unverified.mark")}
    </span>
  );
}

/** Beside Send, always in sight: where the request goes, and the menu to go elsewhere. */
export function EnvironmentPicker({ environments, button, actions }: { environments: Environments | null; button: RefObject<HTMLButtonElement | null>; actions: EnvironmentActions }) {
  const { t } = useTranslation("shell");
  const [at, setAt] = useState<{ readonly x: number; readonly y: number } | null>(null);
  if (environments === null) return null;
  const { state, chosen } = environments;
  const one = chosen.kind === "one" ? chosen.environment : null;
  const name = chosen.kind === "none" ? t("environment.none") : chosen.kind === "gone" ? t("environment.gone", { name: chosen.id }) : chosen.environment.name;

  const describe = (environment: EnvironmentItem): string | undefined => {
    const kind = describeType(environment);
    const what = !environment.unverified ? kind : kind === undefined ? t("unverified.mark") : t("unverified.with", { type: kind });
    if (environment.team === null) return what;
    return what === undefined ? t("environment.ofTeam", { team: environment.team }) : t("environment.ofTeamWith", { team: environment.team, type: what });
  };
  const describeType = ({ type, label, problem }: EnvironmentItem): string | undefined => {
    if (problem !== null) return fileProblemText(t, problem);
    if (type === null) return label ?? undefined;
    const kind = typeName(t, type);
    if (type.asksBeforeEverySend) return t("environment.asksEverySend", { type: kind });
    return type.asksBeforeChanges ? t("environment.asksChanges", { type: kind }) : kind;
  };
  const items: MenuItem[] = [
    { id: "none", label: t("environment.none"), checked: chosen.kind === "none", onSelect: () => actions.choose(null) },
    ...state.environments.map((environment): MenuItem => {
      const detail = describe(environment);
      return {
        id: `environment-${environment.id}`,
        label: environment.name,
        checked: environment.id === one?.id,
        disabled: environment.problem !== null,
        ...(detail === undefined ? {} : { detail }),
        onSelect: () => actions.choose(environment.id),
      };
    }),
    ...state.problems.map((problem, at): MenuItem => ({ id: `problem-${at}`, label: t("environment.doesNotLoad"), detail: fileProblemText(t, problem), disabled: true, onSelect: () => undefined })),
    ...(one !== null && one.problem === null
      ? [
          { id: "edit", label: t("environment.edit", { name: one.name }), separatorBefore: true, onSelect: () => actions.edit(one.id) },
          { id: "duplicate", label: t("environment.duplicate", { name: one.name }), onSelect: () => actions.duplicate(one.id) },
        ]
      : []),
    { id: "new", label: t("environment.new"), separatorBefore: one === null || one.problem !== null, onSelect: actions.create },
    ...(canCompare(state) ? [{ id: "compare", label: t("environment.compare"), onSelect: actions.compare }] : []),
    ...(chosen.kind === "gone" ? [] : [{ id: "cookies", label: t("cookies.open"), separatorBefore: true, onSelect: actions.cookies }]),
    { id: "network-profiles", label: t("networkProfiles.manage"), separatorBefore: chosen.kind === "gone", onSelect: actions.networkProfiles },
  ];
  const summary = one === null ? undefined : describe(one);
  const label = t("environment.label", { name: summary === undefined ? name : t("environment.withType", { name, type: summary }) });
  const keys = shownKeys("choose_environment");
  return (
    <>
      <button
        ref={button}
        type="button"
        className="button environment-picker"
        aria-haspopup="menu"
        aria-expanded={at !== null}
        aria-label={label}
        title={keys === "" ? label : t("withShortcut", { label, shortcut: keys })}
        onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          setAt({ x: box.left, y: box.bottom });
        }}
      >
        {(chosen.kind === "gone" || (one !== null && one.problem !== null)) && <Icon name="error" />}
        <span className="environment-name">{name}</span>
        {one !== null && one.team !== null && <span className="environment-name environment-team">{one.team}</span>}
        {one !== null && <TypeBadge environment={one} />}
        {one !== null && one.unverified && <UnverifiedMark />}
        <Icon name="chevronOpen" />
      </button>
      {at !== null && <Menu x={at.x} y={at.y} label={t("environment.choose")} items={items} onClose={() => setAt(null)} />}
    </>
  );
}
