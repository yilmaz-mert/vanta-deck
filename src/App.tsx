import { MotionConfig } from "framer-motion";
import type { ReactNode } from "react";
import { WindowBoundary } from "@/features/shell/Failed";

/** Around every window's own interface (`main.tsx` loads it). */
export function App({ children }: { children: ReactNode }) {
  return (
    <MotionConfig reducedMotion="user">
      <WindowBoundary>{children}</WindowBoundary>
    </MotionConfig>
  );
}
