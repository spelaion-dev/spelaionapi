// The interface's texts: every one has a key in English and in Spanish, under
// `locales/`, and `scripts/check-i18n.mjs` fails the build when one is missing in either. The
// language is the settings' choice: the system's by default, English when the system
// asks for neither.
import i18n from "i18next";
import { initReactI18next } from "react-i18next";
import type { LanguageItem } from "./bindings";
import enShell from "./locales/en/shell.json";
import esShell from "./locales/es/shell.json";
import { chosenLanguage, LANGUAGES } from "./language";

const systemLanguages = () => (navigator.languages?.length ? navigator.languages : [navigator.language]);

void i18n.use(initReactI18next).init({
  resources: {
    en: { shell: enShell },
    es: { shell: esShell },
  },
  lng: chosenLanguage("system", systemLanguages()),
  fallbackLng: "en",
  supportedLngs: [...LANGUAGES],
  ns: ["shell"],
  defaultNS: "shell",
  initAsync: false,
  interpolation: { escapeValue: false }, // React escapes interpolated text when rendering.
});
document.documentElement.lang = i18n.language;

/** Shows the interface in the settings' language, at once: before the first render, and when
 *  the settings change in any window. */
export function applyLanguage(choice: LanguageItem): void {
  const language = chosenLanguage(choice, systemLanguages());
  document.documentElement.lang = language;
  if (i18n.language !== language) void i18n.changeLanguage(language);
}

export default i18n;
