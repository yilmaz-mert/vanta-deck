import { useCallback, useEffect, useRef, useState } from "react";

/** A flag that goes back to `false` by itself: a button's tick after its job went well. */
export function useBriefly(ms = 2200): readonly [boolean, () => void] {
  const [on, setOn] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const show = useCallback(() => {
    window.clearTimeout(timer.current);
    setOn(true);
    timer.current = window.setTimeout(() => setOn(false), ms);
  }, [ms]);
  return [on, show];
}
