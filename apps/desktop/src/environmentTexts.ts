// The names of the environment types that are always there, in the interface's language.
import type { TFunction } from "i18next";
import type { EnvironmentTypeItem_Serialize as EnvironmentTypeItem } from "./bindings";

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
