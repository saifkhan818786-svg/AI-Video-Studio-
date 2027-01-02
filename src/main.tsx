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
    console.error("AI Video Studio UI render error", error, info.componentStack);
  }

  render() {
    if (this.state.hasError) {
      return (
        <main role="alert" style={{ minHeight: "100vh", display: "grid", placeContent: "center", gap: 12, padding: 24, background: "#111318", color: "#e7e9ef", fontFamily: "system-ui, sans-serif" }}>
          <h1>AI Video Studio could not render this screen</h1>
          <p>Reload the app. Project data is committed to the local .avs database after each successful edit.</p>
          <button onClick={() => window.location.reload()} style={{ padding: "10px 14px", width: "fit-content" }}>Reload app</button>
        </main>
      );
    }
    return this.props.children;
  }
}

async function bootstrap() {
  // This frontend hook is included only in the dedicated CI acceptance build.
  if (import.meta.env.VITE_AVS_WDIO === "1") {
    await import("@wdio/tauri-plugin");
  }

  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <ErrorBoundary>
        <App />
      </ErrorBoundary>
    </React.StrictMode>
  );
}

void bootstrap();
