import React from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { ErrorBoundary } from "./ErrorBoundary";
import { InfoProvider } from "./InfoContext";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <InfoProvider>
      <ErrorBoundary label="NEXUS"><App /></ErrorBoundary>
    </InfoProvider>
  </React.StrictMode>,
);
