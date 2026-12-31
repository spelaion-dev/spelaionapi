// What an import says before anything is written: what does not arrive as it was, by kind, each
// with where it was; and what a browser sent, by kind too, for the person to choose.
import type { TFunction } from "i18next";
import type { PostmanLeftOutItem_Serialize as PostmanLeftOutItem, PostmanWhatItem_Serialize as PostmanWhatItem, ProblemReasonItem_Serialize as ProblemReasonItem, SentItem } from "./bindings";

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
    case "bodyCut":
    case "otherAddress":
      return null;
    case "notUnderstood":
      return what.line === null ? null : t("postman.line", { line: what.line });
    case "examples":
    case "checks":
      return String(what.count);
    case "auth":
    case "secondCredential":
    case "bodyKind":
    case "file":
    case "row":
    case "variableOff":
    case "folderVariable":
    case "pathVariable":
    case "nested":
    case "userOfServer":
    case "secretOfServer":
    case "tooLong":
    case "setting":
    case "requestKind":
    case "takenFromAnswer":
    case "part":
    case "notRead":
    case "elsewhere":
    case "notThere":
    case "otherBody":
    case "otherTag":
    case "otherAuth":
    case "tokenAsked":
    case "serverVariable":
    case "noHost":
    case "browserHeader":
    case "literalBraces":
    case "otherCommand":
    case "notRun":
      return what.name;
    case "renamed":
    case "folderVariableMoved":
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

export type Group = { readonly kind: PostmanWhatItem["kind"]; readonly items: readonly string[] };

/** What was left out, by its kind, in the order in which each kind comes first. */
export function groupsOf(t: Say, reason: Reason, leftOut: readonly PostmanLeftOutItem[]): readonly Group[] {
  const groups = new Map<PostmanWhatItem["kind"], string[]>();
  for (const { place, what } of leftOut) {
    const where = place.join(" / ");
    const detail = detailOf(t, reason, what);
    const text = detail === null ? where : where === "" ? detail : t("postman.detailed", { place: where, detail });
    const items = groups.get(what.kind);
    if (items === undefined) groups.set(what.kind, [text]);
    else items.push(text);
  }
  return [...groups].map(([kind, items]) => ({ kind, items }));
}

export type SentKind = SentItem["kind"];
/** What a browser sent of a kind: the place of each one, which is what it is chosen by. */
export type SentGroup = { readonly kind: SentKind; readonly places: readonly number[] };

/** The first ones are what a person looks for in what a page sends. */
const SENT_KINDS = ["data", "page", "script", "font", "media", "style", "image"] as const satisfies readonly SentKind[];

export function sentByKind(sent: readonly SentItem[]): readonly SentGroup[] {
  const all = SENT_KINDS.map((kind) => ({ kind, places: sent.flatMap((one, place) => (one.kind === kind ? [place] : [])) }));
  return all.filter(({ places }) => places.length > 0);
}

export function chosenAtFirst(sent: readonly SentItem[]): ReadonlySet<number> {
  return new Set(sent.flatMap((one, place) => (one.isChosen ? [place] : [])));
}

/** What is chosen once the ones in `places` arrive, or do not. */
export function choosing(chosen: ReadonlySet<number>, places: readonly number[], arrive: boolean): ReadonlySet<number> {
  const next = new Set(chosen);
  for (const place of places) {
    if (arrive) next.add(place);
    else next.delete(place);
  }
  return next;
}
