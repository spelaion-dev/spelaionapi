// Which of the app's languages the interface uses: the one the settings choose, else the first
// of the system's that it has, or English. Kept apart from `i18n.ts` so it can
// be tested without a page.
import type { LanguageItem } from "./bindings";

export const LANGUAGES = ["en", "es"] as const;
export type Language = (typeof LANGUAGES)[number];

/** The first of `languages` (BCP 47 tags, the system's order) that the app has, or English. */
export function systemLanguage(languages: readonly string[]): Language {
  for (const tag of languages) {
    const primary = tag.toLowerCase().split("-")[0];
    const found = LANGUAGES.find((language) => language === primary);
    if (found) return found;
  }
  return "en";
}

/** The language of the interface for the settings' choice, the system's being `languages`. */
export function chosenLanguage(choice: LanguageItem, languages: readonly string[]): Language {
  switch (choice) {
    case "system":
      return systemLanguage(languages);
    case "en":
    case "es":
      return choice;
    default: {
      const unknown: never = choice;
      return unknown;
    }
  }
}
