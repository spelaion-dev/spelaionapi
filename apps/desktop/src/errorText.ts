// "Could not <action>: <detail>", for a command's error: every reason the core types is worded
// here, in the interface's language; what the system said is shown as it said it.
import type { TFunction } from "i18next";
import type { CommandError_Serialize as CommandError, FileProblemItem_Serialize as FileProblemItem, RequestProblemItem, SettingProblemItem } from "./bindings";

type Say = TFunction<"shell">;

export function settingProblemText(t: Say, problem: SettingProblemItem): string {
  switch (problem.kind) {
    case "interfaceSize":
      return t("problems.interfaceSize", { found: problem.found });
    case "fontSize":
      return t("problems.fontSize", { found: problem.found, min: problem.min, max: problem.max });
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
    case "noPathValue":
      return t("problems.noPathValue", { name: problem.name });
    case "unusedPathValue":
      return t("problems.unusedPathValue", { name: problem.name });
    case "literalSecret":
      return t("problems.literalSecret");
    case "noTime":
      return t("problems.noTime");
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

function reasonText(t: Say, reason: FileProblemItem["reason"]): string {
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

export function errorText(t: Say, error: CommandError): string {
  switch (error.kind) {
    case "internal":
      return t("errors.internal", { command: error.command });
    case "noPersonalFolder":
      return t("errors.noPersonalFolder");
    case "doesNotLoad":
      return fileProblemText(t, error.problem);
    case "invalidSetting":
      return settingProblemText(t, error.reason);
    case "notSaved":
    case "window":
      return error.detail;
    default: {
      const unknown: never = error;
      return unknown;
    }
  }
}
