import { Component, type ReactNode, useEffect } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";

/** What is left when drawing the page fails: React takes everything away, the title bar's
 *  buttons too. It says so and offers to close. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override render() {
    return this.state.failed ? <Crashed /> : this.props.children;
  }
}

function Crashed() {
  const { t } = useTranslation("shell");
  // There is nothing left to ask about: the window closes at once, however it is closed.
  useEffect(() => void commands.pageClosesWindow(false), []);
  return (
    <main className="crashed" role="alert" data-tauri-drag-region>
      <h1>{t("crash.title")}</h1>
      <p>{t("crash.text")}</p>
      <button type="button" className="button button-primary" autoFocus onClick={() => void commands.closeWindow()}>
        {t("crash.close")}
      </button>
    </main>
  );
}
