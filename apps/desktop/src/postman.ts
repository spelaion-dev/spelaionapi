// What an import from Postman says before anything is written: what does not arrive as it was,
// by kind, each with where it was.
import type { TFunction } from "i18next";
import type { PostmanLeftOutItem_Serialize as PostmanLeftOutItem, PostmanWhatItem_Serialize as PostmanWhatItem, ProblemReasonItem_Serialize as ProblemReasonItem } from "./bindings";
import { type Group, grouped } from "./leftOut.ts";

type Say = TFunction<"shell">;
/** Why a request cannot be one here, in words. */
type Reason = (t: Say, reason: ProblemReasonItem) => string;

/** The files that are written, one on each line. */
export function linesOf(text: string): readonly string[] {
  return text.split("\n").map((line) => line.trim()).filter((line) => line !== "");
}

/** What there is to say of it besides its kind. */
function detailOf(t: Say, reason: Reason, what: PostmanWhatItem): string | null {
  switch (what.kind) {
    case "script":
    case "bodyNotSent":
    case "bodyOff":
    case "braces":
    case "fragment":
    case "verificationOff":
    case "certificate":
    case "proxy":
      return null;
    case "examples":
      return String(what.count);
    case "auth":
    case "secondCredential":
    case "bodyKind":
    case "file":
    case "row":
    case "variableOff":
    case "folderVariable":
    case "nested":
    case "userOfServer":
    case "tooLong":
    case "setting":
      return what.name;
    case "renamed":
    case "dynamic":
      return t("postman.changed", { from: what.from, to: what.to });
    case "refused":
      return reason(t, what.problem.reason);
    default: {
      const unknown: never = what;
      return unknown;
    }
  }
}

/** What was left out, by its kind. */
export function groupsOf(t: Say, reason: Reason, leftOut: readonly PostmanLeftOutItem[]): readonly Group<PostmanWhatItem["kind"]>[] {
  return grouped(t, leftOut, (what) => detailOf(t, reason, what));
}
