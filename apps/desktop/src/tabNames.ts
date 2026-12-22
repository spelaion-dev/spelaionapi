import type { TFunction } from "i18next";
import { pathNames } from "./address.ts";
import type { Draft } from "./drafts.ts";

/** A tab's name, as people see it. */
export function tabName(t: TFunction<"shell">, { place }: Draft): string {
  return place.kind === "new" ? t("tabs.untitled", { number: place.number }) : place.name;
}

/** The name a new request is offered: the end of its address, or its server. */
export function suggestedName(address: string): string {
  const [whole = ""] = address.trim().split(/[?#]/);
  const names = new Set(pathNames(address).map((name) => `{${name}}`));
  const parts = whole.replace(/^[a-z][\w+.-]*:\/\//i, "").split("/").filter((part) => part !== "");
  return parts.filter((part) => !names.has(part)).pop() ?? "";
}
