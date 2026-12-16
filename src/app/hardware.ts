/**
 * Hardware telemetry and the state of its service, shared by the hardware
 * page and the overview. Rust measures only while somebody asks
 * (`hardware::telemetry`), so the loop here runs exactly as long as a
 * component uses {@link useLiveHardware}.
 */
import { useEffect } from "react";
import { create } from "zustand";
import { type HardwareSample, outOfStep, remember, sampleOf } from "@/lib/hardware-telemetry";
import { errorMessage, type HardwareState, type HardwareTelemetry, ipc } from "@/lib/tauri";

interface HardwareStore {
  /** `null` until read. */
  state: HardwareState | null;
  loadError: string | null;
  /** The latest second; `null` until the first one. */
  telemetry: HardwareTelemetry | null;
  /** The last minute, oldest first. */
  history: HardwareSample[];
}

export const useHardware = create<HardwareStore>()(() => ({ state: null, loadError: null, telemetry: null, history: [] }));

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

const RETRY_MS = 3000;
/** While the two disagree for longer (the service is starting), not every second. */
const RELOAD_MS = 4000;
let reloadedAt = 0;

function accept(telemetry: HardwareTelemetry): void {
  const now = Date.now();
  useHardware.setState((s) => ({ telemetry, history: remember(s.history, sampleOf(telemetry, now)) }));
  const { state } = useHardware.getState();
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
  while (watching > 0) {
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

/** Keeps `telemetry` and `history` current while the component is on screen. */
export function useLiveHardware(): void {
  useEffect(() => {
    watching++;
    void follow();
    return () => {
      watching--;
    };
  }, []);
}
