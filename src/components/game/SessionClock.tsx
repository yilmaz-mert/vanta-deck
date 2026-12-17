import { useEffect, useState } from "react";
import { formatClock } from "@/app/library";
import { everyWhileVisible } from "@/lib/visible-interval";

/** Live `hh:mm:ss` since `startedAt` (unix seconds). Ticks once a second; isolated so only this text re-renders. */
export function SessionClock({ startedAt }: { startedAt: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => everyWhileVisible(() => setNow(Date.now()), 1000), []);
  return <>{formatClock(now / 1000 - startedAt)}</>;
}
