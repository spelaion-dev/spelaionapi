// What an export says before anything is written: what is not there as it is here, by kind, each
// with where it is.
import type { TFunction } from "i18next";
import type { ExportLeftOutItem_Serialize as ExportLeftOutItem, ExportWhatItem_Serialize as ExportWhatItem, ProblemReasonItem_Serialize as ProblemReasonItem } from "./bindings";
import { type Group, grouped } from "./leftOut.ts";

type Say = TFunction<"shell">;
/** Why a file does not load, in words. */
type Reason = (t: Say, reason: ProblemReasonItem) => string;

/** What there is to say of it besides its kind. */
function detailOf(t: Say, reason: Reason, what: ExportWhatItem): string | null {
  switch (what.kind) {
    case "hidden":
    case "secondCredential":
    case "credentialElsewhere":
    case "noBaseUrl":
    case "folderHeaders":
    case "timeouts":
    case "redirects":
    case "braces":
    case "auth":
    case "sameOperation":
    case "body":
    case "hosts":
    case "tls":
      return null;
    case "captures":
      return String(what.count);
    case "secret":
    case "file":
    case "fileWithSecret":
    case "fileNotRead":
    case "pathValue":
    case "off":
    case "header":
    case "method":
    case "noServer":
    case "eachPersons":
    case "environmentType":
    case "tunnel":
    case "renamed":
      return what.name;
    case "broken":
      return reason(t, what.problem.reason);
    default: {
      const unknown: never = what;
      return unknown;
    }
  }
}

export function groupsOf(t: Say, reason: Reason, leftOut: readonly ExportLeftOutItem[]): readonly Group<ExportWhatItem["kind"]>[] {
  return grouped(t, leftOut, (what) => detailOf(t, reason, what));
}
