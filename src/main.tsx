import React from "react";
import ReactDOM from "react-dom/client";
import "./i18n";
import App from "./App";
import { AppErrorBoundary } from "./components/ErrorBoundary";
import { installWebKitClickFix } from "./lib/webkitClickFix";
import "./styles/globals.css";

installWebKitClickFix();

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <AppErrorBoundary>
      <App />
    </AppErrorBoundary>
  </React.StrictMode>
);
