/**
 * Runs `tick` every `ms`, but only while somebody can see the window: hidden
 * in the tray or minimized no timer exists at all. Back on screen it runs at
 * once, so what is shown is never old. Returns the cleanup of an effect.
 * The first run is up to the caller. No Tauri/React import: `pnpm test` runs it.
 */
export function everyWhileVisible(tick: () => void, ms: number): () => void {
  let timer: ReturnType<typeof setInterval> | undefined;
  const stop = () => {
    clearInterval(timer);
    timer = undefined;
  };
  const start = () => {
    stop();
    timer = setInterval(tick, ms);
  };
  const onChange = () => {
    if (document.hidden) return stop();
    tick();
    start();
  };
  if (!document.hidden) start();
  document.addEventListener("visibilitychange", onChange);
  return () => {
    stop();
    document.removeEventListener("visibilitychange", onChange);
  };
}

/**
 * Runs `run` once, as soon as somebody can see the window: at once when they
 * can, else when it comes out of the tray. Returns the cleanup of an effect
 * (nothing runs after it).
 */
export function whenVisible(run: () => void): () => void {
  if (!document.hidden) {
    run();
    return () => {};
  }
  const onChange = () => {
    if (document.hidden) return;
    document.removeEventListener("visibilitychange", onChange);
    run();
  };
  document.addEventListener("visibilitychange", onChange);
  return () => document.removeEventListener("visibilitychange", onChange);
}
