import { useSyncExternalStore } from "react";

/**
 * Motion tokens (docs/DESIGN.md): every curve and duration in code comes from
 * here, and CSS uses the matching `--ease-*` variables in `index.css`
 * (`scripts/design-tokens.test.mjs` refuses a raw curve). Exempt on purpose:
 * the user's brush loader (`.vl-*`) and the splash window.
 */
/** Arrives fast and settles: almost every entrance, glide and resize. */
export const EASE_OUT = [0.22, 1, 0.36, 1] as const;
/** Even both ways: loops and sweeps. */
export const EASE_IN_OUT = [0.45, 0, 0.55, 1] as const;
/** Steady, then settling: a cover flying across the page (`cover-flight.ts`). */
export const EASE_SOFT = [0.25, 0.1, 0.25, 1] as const;
/** The same curves for the Web Animations API and inline styles. */
export const CSS_EASE = {
  out: "cubic-bezier(0.22, 1, 0.36, 1)",
  inOut: "cubic-bezier(0.45, 0, 0.55, 1)",
  soft: "cubic-bezier(0.25, 0.1, 0.25, 1)",
} as const;
/** Durations in seconds (framer-motion); multiply by 1000 for the Web Animations API. */
export const DUR = { fast: 0.15, base: 0.2, slow: 0.42 } as const;

/**
 * Shared motion gate (moved from the removed `components/liquid`): looping
 * signals (VantaLoader, ScanBeam) run only while the window is visible and
 * the user has not asked for reduced motion — a minimized or occluded window
 * (fullscreen game) costs 0 % GPU/FPS. `<html data-window-hidden>` mirrors
 * `document.hidden` so CSS can pause too.
 */
export interface MotionGateState {
  /** `true` only when the window is visible AND reduced motion is not requested. */
  canAnimate: boolean;
  windowHidden: boolean;
  reducedMotion: boolean;
}

const STATIC_SNAPSHOT: MotionGateState = { canAnimate: false, windowHidden: false, reducedMotion: true };
const REDUCED = "(prefers-reduced-motion: reduce)";

let currentSnapshot: MotionGateState = STATIC_SNAPSHOT;
let listenerAttached = false;
const subscribers = new Set<() => void>();

function computeSnapshot(): MotionGateState {
  if (typeof document === "undefined" || typeof window === "undefined") return STATIC_SNAPSHOT;
  const windowHidden = document.hidden;
  const reducedMotion = window.matchMedia(REDUCED).matches;
  document.documentElement.dataset.windowHidden = windowHidden ? "true" : "false";
  const canAnimate = !windowHidden && !reducedMotion;
  if (
    currentSnapshot.canAnimate === canAnimate &&
    currentSnapshot.windowHidden === windowHidden &&
    currentSnapshot.reducedMotion === reducedMotion
  ) {
    return currentSnapshot;
  }
  currentSnapshot = { canAnimate, windowHidden, reducedMotion };
  return currentSnapshot;
}

function ensureGlobalListeners(): void {
  if (listenerAttached || typeof document === "undefined" || typeof window === "undefined") return;
  listenerAttached = true;
  computeSnapshot();
  const notifyAll = () => {
    const prev = currentSnapshot;
    if (prev !== computeSnapshot()) for (const listener of subscribers) listener();
  };
  document.addEventListener("visibilitychange", notifyAll);
  window.matchMedia(REDUCED).addEventListener("change", notifyAll);
}

function subscribe(onStoreChange: () => void): () => void {
  ensureGlobalListeners();
  subscribers.add(onStoreChange);
  return () => {
    subscribers.delete(onStoreChange);
  };
}

function getSnapshot(): MotionGateState {
  ensureGlobalListeners();
  return currentSnapshot;
}

export function useMotionGate(): MotionGateState {
  return useSyncExternalStore(subscribe, getSnapshot, () => STATIC_SNAPSHOT);
}
