import type { TFunction } from "i18next";
import type { WayItem } from "./bindings.ts";

/** Which way a request went, and who said so. */
export function wayText(t: TFunction<"shell">, way: WayItem): string {
  switch (way.kind) {
    case "directly":
      return t("answer.way.directly");
    case "profile":
      return t("answer.way.profile", { name: way.name });
    case "proxy":
      return t(`answer.way.${way.from}`, { address: way.address });
    default: {
      const unknown: never = way;
      return unknown;
    }
  }
}
