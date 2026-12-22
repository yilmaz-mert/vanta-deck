import { type ComponentType, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { initAppearance } from "./app/appearance";
import { mark } from "./lib/page-marks";
import { currentWindowLabel } from "./lib/tauri";
import { closeBrowserMenu } from "./lib/browser-menu";
import "./index.css";

mark("script");

const root = document.getElementById("root");
if (!root) throw new Error("#root element missing from index.html");

initAppearance();
// Development keeps the menu: it holds the inspector.
if (import.meta.env.PROD) closeBrowserMenu();

/**
 * Each window loads only its own interface: the tray panel never loads the
 * shell. Loaded first and rendered then, in one go: a root that first draws an
 * empty `Suspense` shows what it waited for 300 ms later at the earliest.
 */
const loadWindow = (): Promise<ComponentType> =>
  currentWindowLabel() === "tray-widget"
    ? import("@/features/tray/TrayWidget").then((m) => m.TrayWidget)
    : import("@/features/shell/open-shell").then((m) => m.openShell());

/** Code that could not be loaded ends on the window's error screen like any other failure. */
const failing = (error: unknown): ComponentType =>
  function NotLoaded(): never {
    throw error;
  };

void loadWindow()
  .catch(failing)
  .then((View) =>
    createRoot(root).render(
      <StrictMode>
        <App>
          <View />
        </App>
      </StrictMode>,
    ),
  );
