import { MotionConfig } from "framer-motion";
import { ReadyScreen } from "@/features/shell/ReadyScreen";
import { TitleBar } from "@/features/shell/TitleBar";

export function App() {
  return (
    <MotionConfig reducedMotion="user">
      <div className="flex h-full flex-col bg-canvas">
        <TitleBar />
        <ReadyScreen />
      </div>
    </MotionConfig>
  );
}
