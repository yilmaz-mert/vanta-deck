/**
 * The "put the PC to sleep" countdown an automation rule started
 * (`vanta://sleep-countdown`). Rust keeps the clock and sleeps the PC only
 * when it runs out; this store just shows it and lets the user cancel.
 */
import { create } from "zustand";
import { errorMessage, events, ipc, type SleepNotice } from "@/lib/tauri";
import { getT } from "@/i18n";
import { notify } from "./notices";

interface SleepState {
  /** The countdown on screen; `null` = none. */
  countdown: SleepNotice | null;
}

export const useSleep = create<SleepState>()(() => ({ countdown: null }));

let initialized = false;

/** Idempotent: follows the countdown and picks up one that began before this window listened. */
export function ensureSleepCountdown(): void {
  if (initialized) return;
  initialized = true;
  void events.onSleepCountdown((notice) => useSleep.setState({ countdown: notice.active ? notice : null }));
  ipc.automation
    .status()
    .then((status) => {
      if (status.sleep) useSleep.setState((s) => ({ countdown: s.countdown ?? status.sleep }));
    })
    .catch(() => {});
}

/** The user cancels; the dialog closes at once, Rust confirms with an event. */
export function cancelSleep(): void {
  useSleep.setState({ countdown: null });
  // A failed cancel must not look like a success: the PC would still sleep.
  ipc.automation.cancelSleep().catch((e) => {
    notify({ tone: "error", title: getT().automation.notices.sleepCancelFailed, message: errorMessage(e) });
    void ipc.automation
      .status()
      .then((status) => useSleep.setState({ countdown: status.sleep }))
      .catch(() => {});
  });
}

/** Whole seconds left until `deadlineAt` (unix seconds), never below 0. */
export function secondsLeft(deadlineAt: number, nowMs: number): number {
  return Math.max(0, Math.ceil(deadlineAt - nowMs / 1000));
}
