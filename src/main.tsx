import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import { initAppearance } from "./app/appearance";
import { mark } from "./lib/page-marks";
import "./index.css";

mark("script");

const root = document.getElementById("root");
if (!root) throw new Error("#root element missing from index.html");

initAppearance();

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
