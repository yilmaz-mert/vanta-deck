/**
 * Hardware telemetry and the state of its service, shared by the hardware
 * page and the overview. Rust measures only while somebody asks
 * (`hardware::telemetry`), so the loop here runs exactly as long as a
 * component uses {@link useLiveHardware} and the window is on screen: in the
 * tray or minimized nothing is asked (0.2.3), back on screen at once.
 */
import { useEffect } from "react";
import { create } from "zustand";
import { answerAfter, type FanSocket, type HardwareSample, keepSockets, outOfStep, remember, sampleOf, type ServiceAnswer, socketsOf } from "@/lib/hardware-telemetry";
import { errorMessage, type HardwareState, type HardwareTelemetry, ipc } from "@/lib/tauri";

interface HardwareStore {
  /** `null` until read. */
  state: HardwareState | null;
  loadError: string | null;
  /** The latest second; `null` until the first one. */
  telemetry: HardwareTelemetry | null;
  /** The last minute, oldest first. */
  history: HardwareSample[];
  /** The motherboard's fan sockets; another array only when one of them changes. */
  sockets: FanSocket[];
  /** Of the service, while it is said to run. */
  answer: ServiceAnswer;
  /** No measurement for a while: the numbers on the page are old. */
  stale: boolean;
}

export const useHardware = create<HardwareStore>()(() => ({ state: null, loadError: null, telemetry: null, history: [], sockets: [], answer: "waiting", stale: false }));

/** Counts changes: an answer asked for before one is older than it. */
let changes = 0;

/** Every command answers with the state after it. */
export function acceptHardware(state: HardwareState): void {
  changes++;
  useHardware.setState({ state, loadError: null });
}

export async function loadHardware(): Promise<void> {
  const before = changes;
  try {
    const state = await ipc.hardware.state();
    if (before === changes) acceptHardware(state);
  } catch (e) {
    if (before === changes) useHardware.setState({ loadError: errorMessage(e) });
  }
}

/** The service's state while the component is on screen. Another program may have started or stopped it meanwhile. */
export function useFreshHardware(): void {
  useEffect(() => {
    const look = () => void loadHardware();
    look();
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, []);
}

const RETRY_MS = 3000;
/** While the two disagree for longer (the service is starting), not every second. */
const RELOAD_MS = 4000;
let reloadedAt = 0;
/** One comes every second. */
const STALE_MS = 5000;
let staleTimer = 0;
let measuredAt = 0;
let answeredAt = 0;

function accept(telemetry: HardwareTelemetry): void {
  const now = Date.now();
  const { state, answer: before } = useHardware.getState();
  const running = state?.status.state === "running";
  // Nobody looked for a while: silence counts from now on.
  if (telemetry.service !== null || !running || now - measuredAt > STALE_MS) answeredAt = now;
  measuredAt = now;
  const answer = telemetry.service !== null ? answerAfter(before, null) : running ? answerAfter(before, now - answeredAt) : "waiting";
  useHardware.setState((s) => ({
    telemetry,
    history: remember(s.history, sampleOf(telemetry, now)),
    sockets: telemetry.service === null && answer === "yes" ? s.sockets : keepSockets(s.sockets, socketsOf(telemetry)),
    answer,
    stale: false,
  }));
  window.clearTimeout(staleTimer);
  // Out of sight nothing comes, and nothing is shown to be old: back on screen the next second arrives.
  staleTimer = window.setTimeout(() => useHardware.setState({ stale: watching > 0 && !document.hidden }), STALE_MS);
  if (state !== null && outOfStep(state, telemetry) && now - reloadedAt > RELOAD_MS) {
    reloadedAt = now;
    void loadHardware();
  }
}

let watching = 0;
let following = false;

async function follow(): Promise<void> {
  if (following) return;
  following = true;
  let after: number | null = null;
  // Hidden (tray, minimized): the loop ends, and Rust stops measuring a few seconds later.
  while (watching > 0 && !document.hidden) {
    try {
      const next = await ipc.hardware.nextTelemetry(after);
      after = next.seq;
      accept(next);
    } catch {
      await new Promise((resolve) => window.setTimeout(resolve, RETRY_MS));
    }
  }
  following = false;
}

/** Back on screen: the loop starts again (a gap starts a new minute, `remember`). */
function onVisibility(): void {
  if (!document.hidden && watching > 0) void follow();
}

/** Keeps `telemetry` and `history` current while the component is on screen. */
export function useLiveHardware(): void {
  useEffect(() => {
    watching++;
    void follow();
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
      watching--;
      // What comes when somebody looks again is fresh.
      if (watching === 0) useHardware.setState({ stale: false });
    };
  }, []);
}
