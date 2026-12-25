/**
 * ClawdStage as Rust reports it, and what the user does about it. Kept outside
 * the section: a download or a start is not lost when another tab is opened.
 * The state is asked for only while the section is on the screen, and again
 * and again only while something can change by itself.
 */
import { useEffect } from "react";
import { create } from "zustand";
import { useClawdstageUpdate } from "@/app/clawdstage-update";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { type ClawdstageCardChanges, type ClawdstageLive, type ClawdstageState, errorMessage, ipc } from "@/lib/tauri";
import { everyWhileVisible } from "@/lib/visible-interval";
import { changesByItself } from "./clawdstage-view";

export type ClawdstageAction = "install" | "remove" | "switch" | "pause" | "hooks" | "clean" | "hide";

interface ClawdstageStore {
  /** `null` until read. */
  state: ClawdstageState | null;
  loadError: string | null;
  /** When `state` was read: the card's clock. */
  at: number;
  /** What it said last. Switched off, the section keeps showing it, at rest. */
  live: ClawdstageLive | null;
  busy: ClawdstageAction | null;
  /** Where the main switch was put, until Rust has answered. */
  wanted: boolean | null;
  /** The open question. `connect`: only the hooks, it runs already. */
  asking: "switchOn" | "connect" | "remove" | null;
  ask: (asking: ClawdstageStore["asking"]) => void;
}

export const useClawdstage = create<ClawdstageStore>()((set) => ({
  state: null,
  loadError: null,
  at: 0,
  live: null,
  busy: null,
  wanted: null,
  asking: null,
  ask: (asking) => set({ asking }),
}));

/** Counts changes: an answer asked for before one is older than it. */
let changes = 0;
let asking = false;

function show(state: ClawdstageState): void {
  useClawdstage.setState((s) => ({ state, loadError: null, at: Date.now(), live: state.installed ? (state.live ?? s.live) : null }));
}

/** Never two at a time. */
async function load(): Promise<void> {
  if (asking) return;
  asking = true;
  const before = changes;
  try {
    const state = await ipc.clawdstage.state();
    if (before === changes) show(state);
  } catch (e) {
    if (before === changes) useClawdstage.setState({ loadError: errorMessage(e) });
  } finally {
    asking = false;
  }
}

/** Keeps the state fresh while the component is on the screen. */
export function useFreshClawdstage(): void {
  useEffect(() => {
    void load();
    const stop = everyWhileVisible(() => {
      const { state, busy } = useClawdstage.getState();
      if (state === null || busy !== null || changesByItself(state)) void load();
    }, 1000);
    return () => {
      stop();
      // A question left open does not wait behind another tab.
      useClawdstage.setState({ asking: null });
    };
  }, []);
}

/** Quietly: the page shows what is there, and the next time will do as well. */
export async function lookForUpdate(): Promise<void> {
  const before = changes;
  try {
    const state = await ipc.clawdstage.lookForUpdate();
    if (before === changes) show(state);
  } catch (e) {
    console.error("clawdstage: could not look for an update", e);
  }
}

/** A change the state answers. `false` when it did not happen; the user is told. */
async function change(title: string, work: () => Promise<ClawdstageState>): Promise<boolean> {
  try {
    const state = await work();
    changes++;
    show(state);
    return true;
  } catch (e) {
    changes++;
    notify({ tone: "error", title, message: errorMessage(e) });
    // What stopped half way may have changed something: show what is.
    void load();
    return false;
  }
}

/** One at a time; Rust refuses a second one too. */
async function run(action: ClawdstageAction, title: string, work: () => Promise<ClawdstageState>): Promise<boolean> {
  if (useClawdstage.getState().busy !== null) return false;
  useClawdstage.setState({ busy: action });
  try {
    return await change(title, work);
  } finally {
    useClawdstage.setState({ busy: null });
  }
}

export const install = () => run("install", getT().clawdstage.failed.install, ipc.clawdstage.install);

/** Switching off also cuts a start short, so it does not wait for one. */
export async function turnOff(): Promise<boolean> {
  useClawdstage.setState({ busy: "switch", wanted: false });
  try {
    return await change(getT().clawdstage.failed.switchOff, () => ipc.clawdstage.switch(false, false));
  } finally {
    useClawdstage.setState({ busy: null, wanted: null });
  }
}

/** `agree`: the user has just said yes in the consent window. */
export async function turnOn(agree: boolean): Promise<boolean> {
  if (useClawdstage.getState().busy !== null) return false;
  useClawdstage.setState({ busy: "switch", wanted: true });
  try {
    return await change(getT().clawdstage.failed.switchOn, () => ipc.clawdstage.switch(true, agree));
  } finally {
    // Switched off meanwhile, that one is still being waited for.
    if (useClawdstage.getState().wanted === true) useClawdstage.setState({ busy: null, wanted: null });
  }
}

/** The switch and "Try again": without the user's yes the question comes first. */
export function turnOnOrAsk(): void {
  if (useClawdstage.getState().state?.agreed) void turnOn(false);
  else useClawdstage.getState().ask("switchOn");
}

export const pause = (on: boolean) => run("pause", getT().clawdstage.failed.change, () => ipc.clawdstage.pause(on));
export const setHooks = (on: boolean) => run("hooks", on ? getT().clawdstage.failed.hooks : getT().clawdstage.failed.disconnect, () => ipc.clawdstage.setHooks(on));
export const cleanHooks = () => run("clean", getT().clawdstage.failed.clean, ipc.clawdstage.cleanHooks);
export const hide = (entry: string, hidden: boolean) => run("hide", getT().clawdstage.failed.change, () => ipc.clawdstage.hide(entry, hidden));
export const setPauseInGames = (on: boolean) => change(getT().clawdstage.failed.change, () => ipc.clawdstage.setPauseInGames(on));
export const changeCard = (changes: ClawdstageCardChanges) => change(getT().clawdstage.failed.change, () => ipc.clawdstage.change(changes));

/** Not `busy`: the old one runs on while the new one is downloaded, and can be paused or switched off. */
export async function update(): Promise<void> {
  if (useClawdstageUpdate.getState().running) return;
  useClawdstageUpdate.setState({ running: true });
  const before = useClawdstage.getState().state?.version;
  const t = getT().clawdstage;
  try {
    if (!(await change(t.failed.update, ipc.clawdstage.update))) return;
    // Switched off meanwhile it is still the old one; with its port taken the section says so.
    const now = useClawdstage.getState().state;
    if (now?.phase === "running" && now.version !== before) notify({ tone: "success", title: t.update.done(now.version) });
  } finally {
    useClawdstageUpdate.setState({ running: false });
  }
}

export async function remove(deleteSettings: boolean): Promise<void> {
  useClawdstage.setState({ asking: null });
  const t = getT().clawdstage;
  if (await run("remove", t.failed.remove, () => ipc.clawdstage.uninstall(deleteSettings))) notify({ tone: "success", title: t.remove.done });
}
