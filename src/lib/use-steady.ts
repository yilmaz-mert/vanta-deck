import { useEffect, useRef, useState } from "react";

/**
 * `active`, without the flicker: it turns on only for work that lasts (`after`
 * ms) and then stays on for a moment (`atLeast` ms). For what appears while
 * work runs; a job that is over in a blink shows nothing. Work already running
 * at mount shows at once.
 */
export function useSteady(active: boolean, after = 400, atLeast = 600): boolean {
  const [steady, setSteady] = useState(active);
  const since = useRef(0);
  useEffect(() => {
    if (active === steady) return;
    const wait = active ? after : Math.max(0, since.current + atLeast - performance.now());
    const timer = window.setTimeout(() => {
      since.current = performance.now();
      setSteady(active);
    }, wait);
    return () => window.clearTimeout(timer);
  }, [active, steady, after, atLeast]);
  return steady;
}
