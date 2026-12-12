import { useEffect, useEffectEvent } from "react";
import type { UnlistenFn } from "./tauri";

/**
 * Subscribes for the component's lifetime to an async Tauri source such as
 * `events.onOpenCommandPalette` or `appWindow.onResized`.
 *
 * `handler` always sees the latest props/state without re-subscribing.
 * `subscribe` must be stable (module-level functions are). Safe against
 * unmounting before the subscription promise settles.
 */
export function useSubscription(
  subscribe: (handler: () => void) => Promise<UnlistenFn>,
  handler: () => void,
): void {
  const onEvent = useEffectEvent(handler);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    subscribe(() => onEvent())
      .then((off) => {
        if (disposed) off();
        else unlisten = off;
      })
      .catch((err: unknown) => console.error("subscription failed", err));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [subscribe]);
}
