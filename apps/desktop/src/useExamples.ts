// The examples of a saved request, as their files are.
import { useEffect, useState } from "react";
import { type CommandError_Serialize as CommandError, commands, type ExamplesItem_Serialize as ExamplesItem } from "./bindings";

export type Examples =
  /** They are being read, or the request is not saved. */
  | { readonly kind: "unknown" }
  | { readonly kind: "read"; readonly found: ExamplesItem }
  | { readonly kind: "failed"; readonly error: CommandError };

const UNKNOWN: Examples = { kind: "unknown" };

/** The ones of `request`, read again each time that the requests are (`files`): somebody may have
 *  changed them elsewhere. Not for a tab that is not in sight. */
export function useExamples(request: string | null, files: unknown, inSight: boolean): Examples {
  const [read, setRead] = useState<{ readonly of: string | null; readonly examples: Examples }>({ of: null, examples: UNKNOWN });
  useEffect(() => {
    if (request === null || !inSight) return;
    let gone = false;
    void commands.listExamples(request).then((result) => {
      if (!gone) setRead({ of: request, examples: result.status === "ok" ? { kind: "read", found: result.data } : { kind: "failed", error: result.error } });
    });
    return () => {
      gone = true;
    };
  }, [request, files, inSight]);
  return read.of === request ? read.examples : UNKNOWN;
}
