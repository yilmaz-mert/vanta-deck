import { MotionConfig } from "framer-motion";
import { lazy, Suspense } from "react";
import { WindowBoundary } from "@/features/shell/Failed";
import { currentWindowLabel } from "@/lib/tauri";

// Each window downloads only its own UI: the tray widget never loads the main shell.
const MainShell = lazy(() => import("@/features/shell/MainShell").then((m) => ({ default: m.MainShell })));
const TrayWidget = lazy(() => import("@/features/tray/TrayWidget").then((m) => ({ default: m.TrayWidget })));

const windowLabel = currentWindowLabel();

export function App() {
  return (
    <MotionConfig reducedMotion="user">
      <WindowBoundary>
        <Suspense fallback={null}>{windowLabel === "tray-widget" ? <TrayWidget /> : <MainShell />}</Suspense>
      </WindowBoundary>
    </MotionConfig>
  );
}
