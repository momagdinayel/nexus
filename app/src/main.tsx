import React from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { ErrorBoundary } from "./ErrorBoundary";
import { InfoProvider } from "./InfoContext";
import { initLang } from "./i18n";
import "./styles.css";

initLang(); // before the first draw, so the first screen is already in the right language

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <InfoProvider>
      <ErrorBoundary label="NEXUS"><App /></ErrorBoundary>
    </InfoProvider>
  </React.StrictMode>,
);
