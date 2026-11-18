import React, { lazy, Suspense } from "react";
import ReactDOM from "react-dom/client";
import "./index.css";
import { getBackend } from "./api/select";
import { App } from "./app/App";
import { setBackend } from "./app/backendRef";

const SelfTestPage = lazy(() => import("./viewers/selftest/SelfTestPage").then((m) => ({ default: m.SelfTestPage })));

const root = ReactDOM.createRoot(document.getElementById("root")!);

getBackend()
  .then((b) => {
    setBackend(b);
    // `/#/selftest` is the protocol self-test page (WP-63).
    const selftest = location.hash.startsWith("#/selftest");
    root.render(
      <React.StrictMode>
        {selftest ? (
          <Suspense fallback={null}>
            <SelfTestPage />
          </Suspense>
        ) : (
          <App />
        )}
      </React.StrictMode>,
    );
  })
  .catch((e) => {
    console.error(e);
    root.render(
      <div style={{ padding: 24, fontSize: 13 }}>
        <strong>Assetarium couldn't start.</strong>
        <pre style={{ whiteSpace: "pre-wrap" }}>{String(e)}</pre>
      </div>,
    );
  });
