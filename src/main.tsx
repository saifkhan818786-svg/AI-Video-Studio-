import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./styles.css";

type ErrorBoundaryState = { hasError: boolean };

class ErrorBoundary extends React.Component<React.PropsWithChildren, ErrorBoundaryState> {
  state: ErrorBoundaryState = { hasError: false };

  static getDerivedStateFromError(): ErrorBoundaryState {
    return { hasError: true };
  }

  componentDidCatch(error: Error, info: React.ErrorInfo) {
    // Keep diagnostics in the developer console without exposing details in the UI.
    console.error("AI Video Studio UI render error", error, info.componentStack);
  }

  render() {
    if (this.state.hasError) {
      return (
        <main role="alert" style={{ minHeight: "100vh", display: "grid", placeContent: "center", gap: 12, padding: 24, background: "#111318", color: "#e7e9ef", fontFamily: "system-ui, sans-serif" }}>
          <h1>AI Video Studio could not render this screen</h1>
          <p>Try reloading the app. Your project data is not connected to this UI shell.</p>
          <button onClick={() => window.location.reload()} style={{ padding: "10px 14px", width: "fit-content" }}>Reload app</button>
        </main>
      );
    }
    return this.props.children;
  }
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>
);
