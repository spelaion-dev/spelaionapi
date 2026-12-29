import { useEffect, useState } from "react";
import { commands, type EnvironmentItem_Serialize as EnvironmentItem, type UsedVariableItem_Serialize as UsedVariableItem } from "./bindings";
import type { Environments } from "./useEnvironments";

export type Worth = UsedVariableItem["worth"];

/** What each variable is worth where a request would be sent now. The core says it, and gives no
 *  secret. */
export type Variables = {
  /** `null`: none is chosen, and only what was captured without one has a value. */
  readonly environment: EnvironmentItem | null;
  /** In alphabetical order. */
  readonly all: readonly UsedVariableItem[];
  readonly worth: ReadonlyMap<string, Worth>;
};

/** Whether a variable that is worth `worth` can be sent. */
export function hasValue(worth: Worth | undefined): boolean {
  if (worth === undefined) return false;
  switch (worth.kind) {
    case "text":
    case "hidden":
    case "secret":
    case "captured":
      return true;
    case "notCaptured":
    case "none":
    case "missing":
    case "userFile":
      return false;
    default: {
      const unknown: never = worth;
      return unknown;
    }
  }
}

/** What a request of `folder` could use in the environment that is chosen; `null` while it is not
 *  known, or when that does not load. It is asked for again when the environments are read again
 *  and when what was captured is something else, which `captured` counts. */
export function useVariables(environments: Environments | null, folder: string | null, captured: number): Variables | null {
  const [known, setKnown] = useState<{ readonly of: string | null; readonly variables: Variables } | null>(null);
  const active = environments?.state.active ?? null;
  useEffect(() => {
    if (environments === null) return;
    let isLast = true;
    const { chosen } = environments;
    const environment = chosen.kind === "one" ? chosen.environment : null;
    void commands.variablesOf(active, folder).then((result) => {
      if (!isLast) return;
      if (result.status === "error") return setKnown(null);
      setKnown({ of: active, variables: { environment, all: result.data, worth: new Map(result.data.map(({ name, worth }) => [name, worth])) } });
    });
    return () => {
      isLast = false;
    };
  }, [active, environments, folder, captured]);
  // Never those of the environment that was chosen before.
  return environments !== null && known?.of === active ? known.variables : null;
}
