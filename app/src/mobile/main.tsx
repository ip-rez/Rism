// Android mobile entry point: disables desktop browser context menu outside text inputs,
// wraps MobileApp in a Safe-Mode ErrorBoundary so no JS exception can ever white-screen launch.

import { Component, type ErrorInfo, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "../mobile/mobile.css";
import { setLanguage, t } from "../lib/i18n";
import { useApp } from "../lib/store";
import { attempt } from "../lib/ui";
import { MobileApp } from "./MobileApp";

const NOT_TEXT = new Set(["button", "checkbox", "radio", "range", "submit", "reset", "file", "image", "color"]);
function wantsWebMenu(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.closest("input, textarea, [contenteditable]")) {
    const field = target.closest("input, textarea, [contenteditable]");
    if (field instanceof HTMLInputElement) return !NOT_TEXT.has(field.type);
    if (field instanceof HTMLTextAreaElement || (field instanceof HTMLElement && field.isContentEditable)) return true;
  }
  const sel = window.getSelection();
  return !!sel && !sel.isCollapsed && sel.toString().trim() !== "" && sel.containsNode(target, true);
}

window.addEventListener("contextmenu", (e) => {
  if (!wantsWebMenu(e.target)) e.preventDefault();
});

interface EBState { error: Error | null; }
class MobileErrorBoundary extends Component<{ children: ReactNode }, EBState> {
  state: EBState = { error: null };
  static getDerivedStateFromError(error: Error): EBState {
    return { error };
  }
  componentDidCatch(error: Error, info: ErrorInfo) {
    try {
      localStorage.setItem("rism.lastJsError", `${error.message}\n${info.componentStack ?? ""}`);
    } catch { /* ignore */ }
  }
  render() {
    if (this.state.error) {
      return (
        <div className="m-shell m-boot-splash" style={{ padding: 24, textAlign: "center" }}>
          <div className="m-boot-splash__center" style={{ maxWidth: 340 }}>
            <img src="/rism-logo.png" alt="Rism" className="m-boot-splash__logo" width={64} height={64} />
            <span className="m-boot-splash__name">Rism</span>
            <p style={{ fontSize: 13.5, opacity: 0.78, lineHeight: 1.5 }}>{t("Rism could not start")}</p>
            <button
              type="button"
              className="m-btn m-btn--primary"
              onClick={() => {
                this.setState({ error: null });
                void attempt(useApp.getState().init(), t("Rism could not start"));
              }}
            >
              {t("Retry")}
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

function MobileRoot() {
  const lang = setLanguage(useApp((s) => s.settings?.general.language));
  void lang;
  return (
    <MobileErrorBoundary>
      <MobileApp />
    </MobileErrorBoundary>
  );
}

void attempt(useApp.getState().init(), t("Rism could not start"));

createRoot(document.getElementById("root")!).render(<MobileRoot />);