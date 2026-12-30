import { useEffect, useState } from "react";
import type { CommandError_Serialize as CommandError } from "./bindings";

/** What the folders of a request give it, as it is known now. */
export type Given<T> = { readonly kind: "asking" } | { readonly kind: "failed"; readonly error: CommandError } | { readonly kind: "known"; readonly said: T };

type Ask<F, T> = (folder: F) => Promise<{ readonly status: "ok"; readonly data: T } | { readonly status: "error"; readonly error: CommandError }>;

/** Who asks again when the files of the requests are read again. */
const asking = new Set<() => void>();

/** The files of the requests were read again: what a folder gives may be another thing now. */
export function filesRead() {
  for (const ask of asking) ask();
}

/** What the core says that `folder` gives to a request. A send reads its files each time, so it
 *  is asked again whenever they are read; what was known stays until the answer. `ask` has to be
 *  the same function each time. */
export function useInherited<F extends string | null, T>(ask: Ask<F, T>, folder: F): Given<T> {
  const [given, setGiven] = useState<Given<T>>({ kind: "asking" });
  useEffect(() => {
    let last = 0;
    const again = () => {
      const mine = (last += 1);
      void ask(folder).then((result) => {
        if (mine === last) setGiven(result.status === "ok" ? { kind: "known", said: result.data } : { kind: "failed", error: result.error });
      });
    };
    again();
    asking.add(again);
    return () => {
      asking.delete(again);
      last += 1;
    };
  }, [ask, folder]);
  return given;
}
