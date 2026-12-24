import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { commands, type CommandError_Serialize as CommandError, type EnvironmentsState_Serialize as EnvironmentsState } from "./bindings";
import { type Chosen, chosenOf } from "./environments";

/** The environments as a tab uses them. Nothing is sent while they are not known: the one that
 *  is chosen may be guarded. */
export type Environments = { readonly state: EnvironmentsState; readonly chosen: Chosen };

const NONE: EnvironmentsState = { environments: [], types: [], tunnels: [], teams: [], problems: [], active: null };

/** The environments of the person and of the teams, and the one that every tab sends in. Their files are read again
 *  when the window comes back to the front: somebody may have changed them elsewhere. */
export function useEnvironments() {
  const [state, setState] = useState<EnvironmentsState | null>(null);
  const [problem, setProblem] = useState<CommandError | null>(null);
  const turn = useRef(0);
  /** The one chosen in this window: what the disk says of it is only for the next time. */
  const active = useRef<string | null | undefined>(undefined);

  const refresh = useCallback(async () => {
    const mine = (turn.current += 1);
    const result = await commands.listEnvironments();
    if (mine !== turn.current) return;
    if (result.status === "ok") {
      if (active.current === undefined) active.current = result.data.active;
      setProblem(null);
      setState({ ...result.data, active: active.current });
      return;
    }
    // With no personal folder there are none, and requests are still sent.
    if (result.error.kind === "noPersonalFolder") setState(NONE);
    else setProblem(result.error);
  }, []);
  useEffect(() => {
    const onFocus = () => void refresh();
    onFocus();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);

  const choose = useCallback(async (id: string | null) => {
    active.current = id;
    setState((now) => now && { ...now, active: id });
    const result = await commands.chooseEnvironment(id);
    setProblem(result.status === "error" ? result.error : null);
  }, []);

  const environments = useMemo<Environments | null>(() => state && { state, chosen: chosenOf(state) }, [state]);
  return { environments, problem, refresh, choose };
}
