
import { t } from "./i18n";import { Component, type ErrorInfo, type ReactNode } from "react";

/**
 * The last safety net: if any screen throws while drawing, show a short message and a way back
 * instead of a blank window. Nothing about the user's files depends on the screen being drawn.
 */
export class ErrorBoundary extends Component<{ children: ReactNode; label?: string }, { failed: boolean; key: number }> {
  state = { failed: false, key: 0 };
  static getDerivedStateFromError() { return { failed: true }; }
  componentDidCatch(_e: Error, _i: ErrorInfo) { /* the message is kept short on purpose; nothing is sent anywhere */ }
  render() {
    if (!this.state.failed) return <div key={this.state.key} style={{ display: "contents" }}>{this.props.children}</div>;
    return (
      <div className="skipped" role="alert">
        <strong>{this.props.label ? t("This part could not be drawn ({label}).", { label: t(this.props.label) }) : t("This part could not be drawn.")}</strong> {t("Your files are not affected.")}
        <div><button className="linklike" onClick={() => this.setState((s) => ({ failed: false, key: s.key + 1 }))}>{t("Try again")}</button></div>
      </div>
    );
  }
}
