import { Component, type ReactNode, useEffect } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";

/** What is left when drawing the page fails: React takes everything away, the title bar's
 *  buttons too. It says so and offers to close. `keeps`: the open tabs are kept for the next
 *  time. When it fails at once, with the tabs that came back, they are put aside: the app would
 *  never open again with them. */
export class ErrorBoundary extends Component<{ children: ReactNode; keeps: boolean }, { failed: boolean; atOnce: boolean }> {
  override state = { failed: false, atOnce: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override componentDidMount() {
    if (!this.state.failed || !this.props.keeps) return;
    void commands.setTabsAside();
    this.setState({ atOnce: true });
  }

  override render() {
    if (!this.state.failed) return this.props.children;
    return <Crashed tabs={!this.props.keeps ? "lost" : this.state.atOnce ? "aside" : "kept"} />;
  }
}

function Crashed({ tabs }: { tabs: "kept" | "aside" | "lost" }) {
  const { t } = useTranslation("shell");
  // There is nothing left to ask about: the window closes at once, however it is closed.
  useEffect(() => void commands.pageClosesWindow(false), []);
  return (
    <main className="crashed" role="alert" data-tauri-drag-region>
      <h1>{t("crash.title")}</h1>
      <p>{t(`crash.tabs.${tabs}`)}</p>
      <button type="button" className="button button-primary" autoFocus onClick={() => void commands.closeWindow()}>
        {t("crash.close")}
      </button>
    </main>
  );
}
