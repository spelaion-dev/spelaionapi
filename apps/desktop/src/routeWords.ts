// How a question of the way to a server is worded.

import type { TFunction } from "i18next";
import type { RouteAsk } from "./sends";

export type TextQuestion = Exclude<RouteAsk["question"], { kind: "unknownHost" }>;

/** How a question of the way is worded: its own server says the last one. */
export function wordsOf(t: TFunction<"shell">, question: TextQuestion): { readonly title: string; readonly text: string; readonly label: string } {
  switch (question.kind) {
    case "passphrase": {
      const { hop, file, again } = question;
      const text = t("ask.passphraseText", { hop, file });
      return { title: t("ask.passphraseTitle"), text: again ? `${t("ask.again")} ${text}` : text, label: t("ask.passphrase") };
    }
    case "password": {
      const { hop, user, host } = question;
      return { title: t("ask.passwordTitle"), text: t("ask.passwordText", { hop, user, host }), label: t("ask.password") };
    }
    case "proxyPassword": {
      const { user, host } = question;
      return { title: t("ask.passwordTitle"), text: t("ask.proxyText", { user, host }), label: t("ask.password") };
    }
    case "challenge": {
      const { hop, host, instructions, prompt } = question;
      const text = [t("ask.challengeText", { hop, host })];
      const said = instructions.kind === "text" ? instructions.text.trim() : "";
      if (said !== "") text.push(t("ask.itSays", { said }));
      if (instructions.kind === "hidden" || prompt.kind === "hidden") text.push(t("ask.notShown"));
      const asks = prompt.kind === "text" ? prompt.text.trim() : "";
      return { title: t("ask.challengeTitle"), text: text.join(" "), label: asks === "" ? t("ask.answer") : asks };
    }
    default: {
      const unknown: never = question;
      return unknown;
    }
  }
}
