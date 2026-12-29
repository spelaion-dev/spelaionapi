// The names of the environment types that are always there, and what is said of a variable's value,
// in the interface's language.
import type { TFunction } from "i18next";
import type { EnvironmentTypeItem_Serialize as EnvironmentTypeItem, UsedVariableItem_Serialize as UsedVariableItem } from "./bindings";
import { fileProblemText, notTakenText } from "./errorText";

export function typeName(t: TFunction<"shell">, { id, name }: EnvironmentTypeItem): string {
  if (name !== null) return name;
  switch (id) {
    case "dev":
    case "test":
    case "prod":
      return t(`environment.types.${id}`);
    // A type of a file that gives it no name.
    default:
      return id;
  }
}

/** What a variable is worth, in words. Of a secret, where it is read, and never its value. */
export function worthText(t: TFunction<"shell">, worth: UsedVariableItem["worth"]): string {
  switch (worth.kind) {
    case "text":
      return worth.text === "" ? t("variables.empty") : worth.text;
    case "hidden":
      return t("variables.hidden");
    case "secret":
      return t("variables.secret", { reference: worth.reference });
    case "captured":
      if (worth.text === null) return t("variables.capturedHidden");
      return worth.text === "" ? t("variables.empty") : worth.text;
    case "notCaptured":
      return t("variables.notCaptured", { why: notTakenText(t, worth.why) });
    case "none":
      return t("variables.none");
    case "missing":
      return t("variables.missing", { names: worth.missing.join(", ") });
    case "userFile":
      return fileProblemText(t, worth.problem);
    default: {
      const unknown: never = worth;
      return unknown;
    }
  }
}
