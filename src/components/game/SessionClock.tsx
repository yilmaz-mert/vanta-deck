import { useEffect, useState } from "react";
import { formatClock } from "@/app/library";

/** Live `hh:mm:ss` since `startedAt` (unix seconds). Ticks once a second; isolated so only this text re-renders. */
export function SessionClock({ startedAt }: { startedAt: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  return <>{formatClock(now / 1000 - startedAt)}</>;
}
