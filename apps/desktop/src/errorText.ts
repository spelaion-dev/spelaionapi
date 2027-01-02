// "Could not <action>: <detail>", for a command's error: every reason the core types is worded
// here, in the interface's language; what the system said is shown as it said it.
import type { TFunction } from "i18next";
import type {
  BodyFileProblemItem,
  ClientFileProblemItem,
  CommandError_Serialize as CommandError,
  DraftProblemItem,
  FolderProblemItem_Serialize as FolderProblemItem,
  EnvironmentProblemItem,
  FileProblemItem_Serialize as FileProblemItem,
  GraphQlProblemItem,
  HistoryProblemItem,
  KeptProblemItem_Serialize as KeptProblemItem,
  NoPictureItem,
  NotFormattedItem,
  NotInEnvironmentItem_Serialize as NotInEnvironmentItem,
  NotPostmanItem,
  NotShownItem,
  ProxyProblemItem,
  PathProblemItem_Serialize as PathProblemItem,
  RequestProblemItem,
  SaveProblemItem_Serialize as SaveProblemItem,
  SearchProblemItem,
  SecretProblemItem_Serialize as SecretProblemItem,
  RouteProblemItem,
  SendErrorItem,
  SettingProblemItem,
  TlsFileProblemItem,
  TunnelProblemItem_Serialize as TunnelProblemItem,
} from "./bindings";

type Say = TFunction<"shell">;

/** Several names in a sentence: the first ones, and how many more there are. */
export function namesInText(t: Say, names: readonly string[]): string {
  const most = 10;
  const first = names.slice(0, most).map((name) => t("tree.quoted", { name })).join(", ");
  return names.length > most ? t("tree.andMore", { names: first, count: names.length - most }) : first;
}

export function settingProblemText(t: Say, problem: SettingProblemItem): string {
  switch (problem.kind) {
    case "interfaceSize":
      return t("problems.interfaceSize", { found: problem.found });
    case "responseSize":
      return t("problems.responseSize", { found: problem.found, min: problem.min, max: problem.max });
    case "fontSize":
      return t("problems.fontSize", { found: problem.found, min: problem.min, max: problem.max });
    case "notFont":
    case "notProxyHost":
    case "notProxyPort":
    case "notProxyUser":
      return t(`problems.${problem.kind}`);
    case "notProxySkip":
      return t("problems.notProxySkip", { number: problem.number });
    case "notCommandId":
      return t("problems.notCommandId", { command: problem.command });
    case "notShortcut":
      return t("problems.notShortcut", { command: problem.command });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function requestProblemText(t: Say, problem: RequestProblemItem): string {
  switch (problem.kind) {
    case "notMethod":
      return t("problems.notMethod");
    case "notHeaderName":
      return t("problems.notHeaderName");
    case "emptyName":
      return t("problems.emptyName");
    case "variableInName":
      return t("problems.variableInName");
    case "noValue":
      return t("problems.noValue");
    case "both":
      return t("problems.both", { first: problem.first, second: problem.second });
    case "neither":
      return t("problems.neither", { first: problem.first, second: problem.second });
    case "notAddress":
      return t("problems.notAddress");
    case "queryInUrl":
      return t("problems.queryInUrl");
    case "credentialsInUrl":
      return t("problems.credentialsInUrl");
    case "braces":
      return t("problems.braces");
    case "madeUpInServer":
      return t("problems.madeUpInServer");
    case "noPathValue":
      return t("problems.noPathValue", { name: problem.name });
    case "unusedPathValue":
      return t("problems.unusedPathValue", { name: problem.name });
    case "literalSecret":
      return t("problems.literalSecret");
    case "noTime":
      return t("problems.noTime");
    case "notVariableName":
      return t("problems.notVariableName");
    case "variableInCapture":
      return t("problems.variableInCapture");
    case "notPath":
      return t("problems.notPath");
    case "noSuchFunction":
      return t("problems.noSuchFunction");
    case "notCookieName":
      return t("problems.notCookieName");
    case "notPattern":
      return t("problems.notPattern");
    case "fileOutside":
      return t("problems.fileOutside");
    case "reservedFile":
      return t("problems.reservedFile");
    case "notInCollection":
      return t("problems.notInCollection");
    case "linkedFolder":
      return t("problems.linkedFolder");
    case "nameNotText":
      return t("problems.nameNotText");
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function environmentProblemText(t: Say, problem: EnvironmentProblemItem): string {
  switch (problem.kind) {
    case "reference":
      return t(`problems.reference.${problem.problem}`);
    case "notVariableName":
    case "sameButCase":
    case "notValue":
    case "notSecret":
    case "notReplaced":
    case "notHost":
    case "noFile":
    case "fileNotBeside":
    case "notEachPersons":
    case "halfIdentity":
    case "unverified":
    case "reservedFile":
    case "nameNotText":
    case "link":
    case "blank":
    case "notPort":
    case "runsAProgram":
      return t(`problems.${problem.kind}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why the cookies of an environment are not kept, or the ones that were are not there. */
export function keptProblemText(t: Say, problem: KeptProblemItem): string {
  switch (problem.kind) {
    case "noPlace":
    case "inUse":
    case "notOpened":
      return t(`cookies.kept.${problem.kind}`);
    case "keychain":
      return t("cookies.kept.keychain", { problem: secretProblemText(t, problem.problem) });
    case "notRead":
    case "notWritten":
    case "notDeleted":
      return t(`cookies.kept.${problem.kind}`, { detail: problem.detail });
  }
}

/** Why a secret was not read, or not kept. */
function secretProblemText(t: Say, problem: SecretProblemItem): string {
  switch (problem.kind) {
    case "noKeychain":
    case "notKept":
    case "printedNothing":
      return t(`secret.${problem.kind}`);
    case "keychain":
      return t("secret.keychain", { detail: problem.detail });
    case "noVariable":
      return t("secret.noVariable", { variable: problem.variable });
    case "notRun":
      return t("secret.notRun", { program: problem.program, detail: problem.detail });
    case "exited":
      return problem.said === null
        ? t("secret.exited", { program: problem.program, status: problem.status })
        : t("secret.exitedSaying", { program: problem.program, status: problem.status, said: problem.said });
    case "timedOut":
    case "partlyStopped":
      return t(`secret.${problem.kind}`, { program: problem.program, seconds: problem.seconds });
    case "notText":
      return t("secret.notText", { program: problem.program });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a certificate or a key is not used. */
function tlsFileProblemText(t: Say, problem: Exclude<TlsFileProblemItem, { kind: "passwordNotRead" }>): string {
  switch (problem.kind) {
    case "unreadable":
      return t("tlsFile.unreadable", { detail: problem.detail });
    case "noValue":
    case "notWhole":
    case "notThere":
    case "notAFile":
    case "outside":
    case "noCertificate":
    case "noKey":
    case "wrongPassword":
    case "unknownEncryption":
    case "tooMuchWork":
    case "badPfx":
    case "anotherKey":
    case "badKey":
    case "badCertificate":
      return t(`tlsFile.${problem.kind}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a network profile is not gone through. */
export function tunnelProblemText(t: Say, problem: TunnelProblemItem): string {
  switch (problem.kind) {
    case "notThere":
    case "ssm":
    case "kubernetes":
      return t(`tunnel.${problem.kind}`);
    case "doesNotLoad":
      return t("tunnel.doesNotLoad", { detail: fileProblemText(t, problem.problem) });
    case "link":
      return t("tunnel.link", { file: problem.file });
    case "before":
      return t("tunnel.before", { program: problem.program });
    case "runsAProgram":
    case "empty":
    case "notWhole":
      return t(`tunnel.${problem.kind}`, { field: problem.field });
    case "missing":
      return t("tunnel.missing", { field: problem.field, missing: problem.missing.join(", ") });
    case "reference":
      return t("tunnel.reference", { field: problem.field, problem: t(`problems.reference.${problem.problem}`) });
    case "secret":
      return t("tunnel.secret", { field: problem.field, problem: secretProblemText(t, problem.problem) });
    case "folder":
      return t("tunnel.folder", { detail: problem.detail });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a request is not sent in its environment. */
function notInEnvironmentText(t: Say, problem: NotInEnvironmentItem): string {
  switch (problem.kind) {
    case "missing":
      return t("inEnvironment.missing", { name: problem.name, missing: problem.missing.join(", ") });
    case "userFile":
      return t("inEnvironment.userFile", { detail: fileProblemText(t, problem.problem) });
    case "reference":
      return t("inEnvironment.reference", { name: problem.name, problem: t(`problems.reference.${problem.problem}`) });
    case "secret":
    case "notKept":
      return t(`inEnvironment.${problem.kind}`, { name: problem.name, problem: secretProblemText(t, problem.problem) });
    case "folder":
      return t("inEnvironment.folder", { detail: problem.detail });
    case "secretInFileName":
    case "secretInHost":
      return t(`inEnvironment.${problem.kind}`, { name: problem.name });
    case "secretElsewhere":
      return t("inEnvironment.secretElsewhere", { names: problem.names.join(", "), to: problem.to });
    case "certificateElsewhere":
      return t("inEnvironment.certificateElsewhere", { to: problem.to });
    case "tlsFile":
      return problem.problem.kind === "passwordNotRead"
        ? t("inEnvironment.passwordNotRead", { file: problem.file, problem: secretProblemText(t, problem.problem.problem) })
        : t("inEnvironment.tlsFile", { file: problem.file, problem: tlsFileProblemText(t, problem.problem) });
    case "tunnel":
      return t("inEnvironment.tunnel", { name: problem.name, problem: tunnelProblemText(t, problem.problem) });
    case "notHost":
      return t("inEnvironment.notHost", { host: problem.host });
    case "notTrusted":
      return t("inEnvironment.notTrusted", { folder: problem.folder });
    case "trust":
      return t("inEnvironment.trust", { detail: problem.detail });
    case "anotherTeams":
    case "changed":
      return t(`inEnvironment.${problem.kind}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

export function reasonText(t: Say, reason: FileProblemItem["reason"]): string {
  switch (reason.kind) {
    case "couldNotRead":
      return t("problems.couldNotRead", { detail: reason.detail });
    case "unknownField":
      return t("problems.unknownField", { field: reason.field });
    case "missingField":
      return t("problems.missingField", { field: reason.field });
    case "syntax":
      return t("problems.syntax");
    case "wrongType":
      return t("problems.wrongType");
    case "unknownValue":
      return t("problems.unknownValue", { expected: reason.expected.join(", ") });
    case "missingSchemaVersion":
      return t("problems.missingSchemaVersion", { expected: reason.expected });
    case "newerVersion":
      return t("problems.newerVersion", { found: reason.found, reads: reason.reads });
    case "wrongSchemaVersion":
      return t("problems.wrongSchemaVersion", { found: reason.found, expected: reason.expected });
    case "setting":
      return t("problems.setting", { field: reason.field, problem: settingProblemText(t, reason.problem) });
    case "request": {
      const problem = requestProblemText(t, reason.problem);
      return reason.field === null ? problem : t("problems.setting", { field: reason.field, problem });
    }
    case "environment": {
      const problem = environmentProblemText(t, reason.problem);
      return reason.field === null ? problem : t("problems.setting", { field: reason.field, problem });
    }
    case "shared":
      return reason.detail;
    default: {
      const unknown: never = reason;
      return unknown;
    }
  }
}

/** Where a file does not load, and why: `settings.toml:3:9: …`. */
export function fileProblemText(t: Say, problem: FileProblemItem): string {
  const place = [problem.file, problem.line, problem.line === null ? null : problem.column].filter((part) => part !== null).join(":");
  return t("problems.at", { place, reason: reasonText(t, problem.reason) });
}

/** Why a file is not one that can be imported. */
function notPostmanText(t: Say, problem: NotPostmanItem): string {
  switch (problem.kind) {
    case "notJson":
    case "notYaml":
    case "unreadable":
      return t(`postman.not.${problem.kind}`, { detail: problem.detail });
    case "neither":
    case "oldFormat":
    case "tooLarge":
    case "tooMany":
    case "swagger":
    case "saysTooMuch":
      return t(`postman.not.${problem.kind}`);
    case "openapiVersion":
      return t("postman.not.openapiVersion", { version: problem.version });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Which file of a body is not sent, and why. */
function bodyFileText(t: Say, file: string, problem: BodyFileProblemItem): string {
  switch (problem.kind) {
    case "noName":
      return t("draft.bodyFile.noName");
    case "notThere":
    case "notAFile":
    case "outside":
    case "notWhole":
      return t(`draft.bodyFile.${problem.kind}`, { file });
    case "unreadable":
      return t("draft.bodyFile.unreadable", { file, detail: problem.detail });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why what a GraphQL server is asked is not sent, or not copied. */
function graphqlProblemText(t: Say, problem: GraphQlProblemItem): string {
  switch (problem.kind) {
    case "variablesNotObject":
    case "noOperation":
    case "tooLongForAddress":
      return t(`draft.graphql.${problem.kind}`);
    case "noSuchOperation":
      return t("draft.graphql.noSuchOperation", { name: problem.name });
    case "notText":
    case "tooLarge":
    case "copiedFromFile":
      return t(`draft.graphql.${problem.kind}`, { file: problem.file });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a request cannot be sent as it is written. */
function draftProblemText(t: Say, problem: DraftProblemItem): string {
  switch (problem.kind) {
    case "notMethod":
      return t("draft.notMethod");
    case "notAddress":
      return t("draft.notAddress");
    case "credentialsInAddress":
      return t("draft.credentialsInAddress");
    case "notHeaderName":
      return t("draft.notHeaderName", { name: problem.name });
    case "notHeaderValue":
      return t("draft.notHeaderValue", { name: problem.name });
    case "headerOfTheBody":
      return t("draft.headerOfTheBody", { name: problem.name });
    case "braces":
      return t("draft.braces");
    case "noPathValue":
      return t("draft.noPathValue", { name: problem.name });
    case "dotsInPath":
      return t("draft.dotsInPath", { name: problem.name });
    case "variable":
      return t("draft.variable", { name: problem.name });
    case "variableInName":
      return t("draft.variableInName", { name: problem.name });
    case "notMadeUp":
      return t("draft.notMadeUp", { name: problem.name });
    case "madeUpHere":
      return t("draft.madeUpHere", { name: problem.name });
    case "tooMuchMadeUp":
      return t("draft.tooMuchMadeUp");
    case "mistyped":
      return t("draft.mistyped");
    case "noBaseUrl":
      return t("draft.noBaseUrl");
    case "serverInPath":
      return t("draft.serverInPath");
    case "twoCredentials":
      return t("draft.twoCredentials");
    case "colonInUser":
      return t("draft.colonInUser");
    case "noKeyName":
      return t("draft.noKeyName");
    case "keyInHeader":
      return t("draft.keyInHeader", { name: problem.name });
    case "notForAws":
      return t(`draft.notForAws.${problem.field}`);
    case "bodyFile":
      return bodyFileText(t, problem.file, problem.problem);
    case "typeOfParts":
      return t("draft.typeOfParts");
    case "graphQl":
      return graphqlProblemText(t, problem.problem);
    case "notTrusted":
      return t("draft.notTrusted");
    case "noTime":
      return t("draft.noTime");
    case "credentialElsewhere":
      return t("draft.credentialElsewhere", { name: problem.name, file: problem.file });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a team's folder was not opened, closed or reviewed. */
function folderProblemText(t: Say, problem: FolderProblemItem): string {
  switch (problem.kind) {
    case "noTeamFolder":
    case "link":
      return t(`folders.not.${problem.kind}`, { folder: problem.folder });
    case "doesNotLoad":
      return fileProblemText(t, problem.problem);
    case "system":
      return t("folders.not.system", { file: problem.file, detail: problem.detail });
    case "notOpen":
    case "noReview":
      return t(`folders.not.${problem.kind}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why the history was not read or written. */
export function historyProblemText(t: Say, problem: HistoryProblemItem): string {
  switch (problem.kind) {
    case "newer":
      return t("history.problem.newer");
    case "unreadable":
      return t("history.problem.unreadable");
    case "system":
      return t("history.problem.system", { detail: problem.detail });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why the file of a program that runs an agent is as it was. */
export function clientFileProblemText(t: Say, problem: ClientFileProblemItem): string {
  switch (problem.kind) {
    case "unreadable":
    case "notWritten":
      return t(`agents.problem.${problem.kind}`, { detail: problem.detail });
    case "notValid":
      return t("agents.problem.notValid", { line: problem.line });
    case "unexpected":
    case "noProgram":
    case "noFolder":
    case "changed":
      return t(`agents.problem.${problem.kind}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a request or a folder was not saved, moved… */
function saveProblemText(t: Say, problem: SaveProblemItem): string {
  switch (problem.kind) {
    case "invalid":
      return reasonText(t, problem.problem.reason);
    case "doesNotLoad":
      return fileProblemText(t, problem.problem);
    case "changed":
    case "noName":
    case "notInCollection":
    case "intoItself":
    case "anotherFolder":
    case "notOpen":
      return t(`notSaved.${problem.kind}`);
    case "exists":
    case "link":
    case "bodyFile":
    case "bodyFileNotTrusted":
      return t(`notSaved.${problem.kind}`, { file: problem.file });
    case "badName":
      return t("notSaved.badName", { name: problem.name });
    case "system":
    case "wouldNotReadBack":
    case "deletedInPart":
      return t(`notSaved.${problem.kind}`, { file: problem.file, detail: problem.detail });
    case "orderLeft":
      return t("notSaved.orderLeft", { files: problem.files.join(", "), detail: saveProblemText(t, problem.problem) });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function notFormattedText(t: Say, problem: NotFormattedItem): string {
  switch (problem.kind) {
    case "notOne":
    case "malformed":
    case "tooLong":
      return t(`answer.notFormatted.${problem.kind}`);
    case "notKept":
      return t("answer.notFormatted.notKept", { detail: problem.detail });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function notShownText(t: Say, problem: NotShownItem): string {
  switch (problem.kind) {
    case "notPicture":
    case "tooLarge":
    case "broken":
    case "tooLong":
    case "locked":
      return t(`answer.notShown.${problem.kind}`);
    case "notRead":
      return t("errors.notRead", { detail: problem.detail });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** What is wrong with a path, or why it finds nothing in this answer. */
function pathProblemText(t: Say, problem: PathProblemItem): string {
  switch (problem.kind) {
    case "written": {
      const { at, mistake } = problem;
      const said = (): string => {
        switch (mistake.kind) {
          case "empty":
          case "tooLong":
          case "written":
          case "variable":
          case "tooDeep":
            return t(`answer.path.mistake.${mistake.kind}`);
          case "function":
            return t("answer.path.mistake.function", { name: mistake.name });
          default: {
            const unknown: never = mistake;
            return unknown;
          }
        }
      };
      return at === null ? said() : t("answer.path.at", { problem: said(), place: at + 1 });
    }
    case "prefix":
      return t("answer.path.at", { problem: t("answer.path.prefix", { name: problem.name }), place: problem.at + 1 });
    case "stopped":
    case "notOne":
    case "malformed":
    case "tooLong":
    case "tooDeep":
    case "tooMany":
      return t(`answer.path.${problem.kind}`);
    case "notRun":
      return t("answer.path.notRun", { detail: problem.detail });
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function searchProblemText(t: Say, problem: SearchProblemItem): string {
  switch (problem.kind) {
    case "empty":
      return t("answer.searchEmpty");
    case "tooLong":
      return t("answer.searchTooLong");
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a step of a network profile failed, by the step. */
function routeProblemText(t: Say, step: string, problem: RouteProblemItem): { readonly text: string; readonly detail: string | null } {
  switch (problem.kind) {
    case "keyChanged":
    case "keyRevoked":
    case "hybridKeyMissing":
      return { text: t(`send.route.${problem.kind}`, { step, place: `${problem.file}:${problem.line}` }), detail: null };
    case "notConfirmed":
      return { text: t("send.route.notConfirmed", { step }), detail: null };
    case "notLetIn":
      return { text: t("send.route.notLetIn", { step, user: problem.user, tried: problem.tried }), detail: null };
    case "noAnswer":
      return { text: t("send.route.noAnswer", { step, seconds: problem.seconds }), detail: null };
    case "other":
      return { text: t("send.route.other", { step }), detail: problem.detail };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why nothing goes by a proxy, nor without it. */
function proxyProblemText(t: Say, problem: ProxyProblemItem): { readonly text: string; readonly detail: string | null } {
  switch (problem.kind) {
    case "settingsNotRead":
    case "noHost":
    case "automatic":
      return { text: t(`send.proxy.${problem.kind}`), detail: null };
    case "notRead":
      return { text: t("send.proxy.notRead"), detail: problem.detail };
    case "notSpoken":
      return { text: t("send.proxy.notSpoken", { scheme: problem.scheme }), detail: null };
    case "badVariable":
      return { text: t("send.proxy.badVariable", { name: problem.name }), detail: null };
    case "asksWho":
      return { text: t("send.proxy.asksWho", { proxy: problem.proxy }), detail: null };
    case "asksOtherwise": {
      const { proxy, ways } = problem;
      return {
        text: ways.length === 0 ? t("send.proxy.asksUnsaid", { proxy }) : t("send.proxy.asksOtherwise", { proxy, ways: ways.join(", ") }),
        detail: null,
      };
    }
    case "notLetIn":
      return { text: t("send.proxy.notLetIn", { proxy: problem.proxy, user: problem.user }), detail: null };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function sendProblemText(t: Say, problem: SendErrorItem["problem"]): { readonly text: string; readonly detail: string | null } {
  switch (problem.kind) {
    case "nameNotFound":
      return { text: t("send.nameNotFound", { host: problem.host }), detail: problem.detail };
    case "notReached":
      return { text: t(`send.notReached.${problem.reason}`, { host: problem.host, port: problem.port }), detail: problem.detail };
    case "route": {
      const { hop, host } = problem;
      return routeProblemText(t, typeof hop === "number" ? t("send.route.hop", { hop, host }) : t("send.route.proxy", { host }), problem.problem);
    }
    case "notReachedFromRoute":
      return { text: t("send.notReachedFromRoute", { host: problem.host, port: problem.port }), detail: problem.detail };
    case "proxy":
      return proxyProblemText(t, problem.problem);
    case "notReachedFromProxy":
      return { text: t("send.notReachedFromProxy", { proxy: problem.proxy, host: problem.host, port: problem.port }), detail: problem.detail };
    case "tls":
      return { text: t(`send.tls.${problem.reason}`, { host: problem.host }), detail: problem.detail };
    case "fileCut":
      return { text: t("send.fileCut", { file: problem.file }), detail: null };
    case "fileUnread":
      return { text: t("send.fileUnread", { file: problem.file }), detail: problem.detail };
    case "bodyChanged":
      return { text: t("send.bodyChanged"), detail: null };
    case "lost":
      return { text: t("send.lost"), detail: problem.detail };
    case "notHttp":
      return { text: t("send.notHttp"), detail: problem.detail };
    case "headersTooLarge":
      return { text: t("send.headersTooLarge"), detail: null };
    case "notDecoded":
      return { text: t("send.notDecoded", { encoding: problem.encoding }), detail: problem.detail };
    case "needsMemory":
      return { text: t("send.needsMemory", { encoding: problem.encoding }), detail: null };
    case "notKept":
      return { text: t("send.notKept"), detail: problem.detail };
    case "tooLong":
      return { text: t("send.tooLong"), detail: null };
    case "timedOut":
      return { text: t(`send.timedOut.${problem.limit}`, { seconds: problem.seconds }), detail: null };
    case "keychainSilent":
      return { text: t("send.keychainSilent", { seconds: problem.seconds }), detail: null };
    case "internal":
      return { text: t("send.internal"), detail: null };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a send failed and whether the server got it, and what the system said. */
export function sendErrorText(t: Say, error: SendErrorItem): { readonly text: string; readonly detail: string | null } {
  const { text, detail } = sendProblemText(t, error.problem);
  return { text: `${text} ${t(`send.arrival.${error.arrival}`)}`, detail };
}

function noPictureText(t: Say, problem: NoPictureItem): string {
  switch (problem.kind) {
    case "file":
      return t(`documentation.noPicture.${problem.problem.kind === "notThere" || problem.problem.kind === "outside" ? problem.problem.kind : "notFile"}`);
    case "notPicture":
    case "tooLarge":
    case "broken":
    case "notWeb":
    case "tooLong":
      return t(`documentation.noPicture.${problem.kind}`);
    case "notRead":
      return t("documentation.noPicture.notRead", { detail: problem.detail });
    case "status":
      return t("documentation.noPicture.status", { status: problem.status });
    case "notSent":
      return sendProblemText(t, problem.problem).text;
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Of a network profile, whose passwords are not the secrets of an environment. */
export function profileErrorText(t: Say, error: CommandError): string {
  if (error.kind === "passwordsNotPutBack")
    return `${profileErrorText(t, error.error)} ${t("networkProfiles.passwordsNotPutBack", { problem: secretProblemText(t, error.problem) })}`;
  if (error.kind !== "secretsNotKept" && error.kind !== "secretsNotForgotten") return errorText(t, error);
  return t(`networkProfiles.${error.kind}`, { problem: secretProblemText(t, error.problem) });
}

export function errorText(t: Say, error: CommandError): string {
  switch (error.kind) {
    case "internal":
      return t("errors.internal", { command: error.command });
    case "noPersonalFolder":
      return t("errors.noPersonalFolder");
    case "tabsNotRead":
      return t("errors.tabsNotRead", { detail: error.detail });
    case "doesNotLoad":
      return fileProblemText(t, error.problem);
    case "invalidSetting":
      return settingProblemText(t, error.reason);
    case "notSent":
      return draftProblemText(t, error.problem);
    case "methodAsAddress":
      return t("code.methodAsAddress", { method: error.method });
    case "request":
      return saveProblemText(t, error.problem);
    case "folderDoesNotLoad":
      return t("draft.folderDoesNotLoad", { detail: fileProblemText(t, error.problem) });
    case "noFolder":
      return t("draft.noFolder", { folder: error.id });
    case "notInEnvironment":
      return notInEnvironmentText(t, error.problem);
    case "noEnvironment":
      return t("inEnvironment.gone", { name: error.id });
    case "environmentDoesNotLoad":
      return t("inEnvironment.doesNotLoad", { detail: fileProblemText(t, error.problem) });
    case "secretsNotKept":
      return t("environment.secretsNotKept", { problem: secretProblemText(t, error.problem) });
    case "secretsNotForgotten":
      return t("environment.secretsNotForgotten", { problem: secretProblemText(t, error.problem) });
    case "passwordsNotPutBack":
      return profileErrorText(t, error);
    case "profileInUse":
      return t("networkProfiles.inUse", { name: error.name, environments: error.by.map(({ environment, team }) => (team === null ? environment : t("networkProfiles.ofTeam", { name: environment, team }))).join(", ") });
    case "keychainDidNotAnswer":
      return t("environment.notCopied", { problem: secretProblemText(t, error.problem) });
    case "notTrusted":
      return t("inEnvironment.notTrusted", { folder: error.folder });
    case "trust":
      return t("folders.trustFailed", { detail: error.detail });
    case "folder":
      return folderProblemText(t, error.problem);
    case "notAsked":
      return t("errors.notAsked");
    case "history":
      return historyProblemText(t, error.problem);
    case "audit":
      return historyProblemText(t, error.problem);
    case "cookie":
      return t(`cookies.problem.${error.problem.kind}`);
    case "cookiesNotKept":
      return keptProblemText(t, error.problem);
    case "cookiesStillKept":
      return error.problem.kind === "keychain" ? t("cookies.kept.stillKept", { problem: secretProblemText(t, error.problem.problem) }) : keptProblemText(t, error.problem);
    case "clientFile":
      return clientFileProblemText(t, error.problem);
    case "notCurl":
      return t(`curl.not.${error.problem}`);
    case "notPostman":
      return t("postman.not.at", { file: error.file, reason: notPostmanText(t, error.problem) });
    case "nothingRead":
      return t("postman.not.gone");
    case "noAnswer":
      return t("errors.noAnswer");
    case "notSearched":
      return searchProblemText(t, error.problem);
    case "noPath":
      return pathProblemText(t, error.problem);
    case "noTable":
      return t(`answer.noTable.${error.problem.kind}`);
    case "notFormatted":
      return notFormattedText(t, error.problem);
    case "notShown":
      return notShownText(t, error.problem);
    case "noPicture":
      return noPictureText(t, error.problem);
    case "pageNotOpened":
      return t("documentation.notOpened", { detail: error.detail });
    case "notRead":
      return t("errors.notRead", { detail: error.detail });
    case "notChosen":
      return t("errors.notChosen", { detail: error.detail });
    case "notSaved":
    case "window":
      return error.detail;
    case "updateCheckFailed":
      return t("updates.checkFailed", { detail: error.detail });
    case "updateGone":
      return t("updates.gone");
    case "updateNotAlone":
      return t("updates.notAlone");
    case "updateRefused":
      return t("updates.refused", { version: error.version, detail: error.detail });
    case "updateFailed":
      return t("updates.failed", { detail: error.detail });
    default: {
      const unknown: never = error;
      return unknown;
    }
  }
}
