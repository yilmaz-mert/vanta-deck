/**
 * What the user does on the hardware page. Kept outside the page: an
 * installation downloads and waits for a UAC prompt, and is not lost when the
 * user looks at another page meanwhile. Measurements and the service's state
 * are in `app/hardware.ts`.
 */
import { create } from "zustand";
import { acceptHardware, loadHardware, useHardware } from "@/app/hardware";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { type CurvePoint, errorMessage, type FanSettings, IpcCallError, ipc } from "@/lib/tauri";
import { BOOST_SECONDS, canRepair } from "./hardware-view";

export type HardwareAction = "install" | "uninstall" | "start" | "stop" | "profile" | "fan" | "boost" | "pause" | "identify" | "calibrate";

interface HardwarePageStore {
  /** One thing at a time; Rust refuses a second one too. */
  busy: HardwareAction | null;
  /** Why installing, starting, stopping or removing failed: stays until the next try. */
  failure: { title: string; message: string; repair: boolean } | null;
  /** The open question. */
  asking: { what: "uninstall" } | { what: "calibrate"; fans: string[] } | null;
  /** The fan in the editor. */
  selected: string | null;
  showHidden: boolean;
  /** Curves of fans that were switched to another mode, so that switching back loses nothing. This session only. */
  curves: Partial<Record<string, CurvePoint[]>>;
  ask: (asking: HardwarePageStore["asking"]) => void;
  select: (fan: string | null) => void;
  setShowHidden: (on: boolean) => void;
  keepCurve: (fan: string, points: CurvePoint[]) => void;
}

export const useHardwarePage = create<HardwarePageStore>()((set) => ({
  busy: null,
  failure: null,
  asking: null,
  selected: null,
  showHidden: false,
  curves: {},
  ask: (asking) => set({ asking }),
  select: (selected) => set({ selected }),
  setShowHidden: (showHidden) => set({ showHidden }),
  keepCurve: (fan, points) => set((s) => ({ curves: { ...s.curves, [fan]: points } })),
}));

/** Failures that stay on the page; the others are a passing notice. */
const LASTING: readonly HardwareAction[] = ["install", "uninstall", "start", "stop"];

/** Runs one action; `false` when it did not happen. */
async function run(action: HardwareAction, title: string, work: () => Promise<void>): Promise<boolean> {
  if (useHardwarePage.getState().busy !== null) return false;
  useHardwarePage.setState({ busy: action, failure: null });
  let done = false;
  try {
    await work();
    done = true;
  } catch (e) {
    const code = e instanceof IpcCallError ? e.coded?.code : undefined;
    if (e instanceof IpcCallError && e.kind === "elevationCancelled") {
      const t = getT().network.dns.notices;
      notify({ tone: "info", title: t.declined, message: t.declinedHint });
    } else if (LASTING.includes(action) || canRepair(code)) {
      useHardwarePage.setState({ failure: { title, message: errorMessage(e), repair: action !== "install" && canRepair(code) } });
    } else {
      notify({ tone: "error", title, message: errorMessage(e) });
    }
  } finally {
    useHardwarePage.setState({ busy: null });
  }
  // What stopped half way may have changed something: show what is.
  if (!done) await loadHardware();
  return done;
}

/** Installs, repairs or updates; Windows asks for administrator approval once. */
export async function installHardware(): Promise<void> {
  const t = getT().hardware.notices;
  const first = useHardware.getState().state?.status.state === "notInstalled";
  const done = await run("install", first ? t.installFailed : t.repairFailed, async () => acceptHardware(await ipc.hardware.install()));
  if (done) notify({ tone: "success", title: first ? t.installed : t.repaired, message: first ? t.installedHint : undefined });
}

export async function uninstallHardware(): Promise<void> {
  const t = getT().hardware.notices;
  useHardwarePage.setState({ asking: null });
  const done = await run("uninstall", t.uninstallFailed, async () => {
    const { pawnioLeft, restartNeeded } = await ipc.hardware.uninstall();
    useHardwarePage.setState({ selected: null });
    notify({ tone: restartNeeded ? "info" : "success", title: t.uninstalled, message: restartNeeded ? t.restartNeeded : pawnioLeft ? t.pawnioLeft : undefined });
  });
  if (done) await loadHardware();
}

export const startHardware = () => run("start", getT().hardware.notices.startFailed, async () => acceptHardware(await ipc.hardware.start()));

export const stopHardware = () => run("stop", getT().hardware.notices.stopFailed, async () => acceptHardware(await ipc.hardware.stop()));

/** Curves kept for switching back belong to the profile they were in. */
export const setProfile = (profile: string) =>
  run("profile", getT().hardware.notices.profileFailed, async () => {
    acceptHardware(await ipc.hardware.setProfile(profile));
    useHardwarePage.setState({ curves: {} });
  });

/** `null`: the fan follows the profile's own settings again. */
export async function setFan(fan: string, settings: FanSettings | null): Promise<boolean> {
  const profile = useHardware.getState().state?.activeProfile;
  if (profile === undefined) return false;
  return run("fan", getT().hardware.notices.fanFailed, async () => acceptHardware(await ipc.hardware.setFan(profile, fan, settings)));
}

export const setFanLabel = (fan: string, name: string | null, hidden: boolean) =>
  run("fan", getT().hardware.notices.labelFailed, async () => acceptHardware(await ipc.hardware.setFanLabel(fan, name, hidden)));

/** The measurements show what these do: the service's answer goes there at once. */
const tell = (action: HardwareAction, work: () => Promise<null>) =>
  run(action, getT().hardware.notices.commandFailed, async () => {
    await work();
  });

export const boost = (on: boolean) => tell("boost", () => ipc.hardware.boost(on ? BOOST_SECONDS : 0));

export const pauseFans = (paused: boolean) => tell("pause", () => ipc.hardware.pause(paused));

export const identifyFan = (fan: string) => tell("identify", () => ipc.hardware.identifyFan(fan));

export async function calibrate(fans: string[]): Promise<void> {
  useHardwarePage.setState({ asking: null });
  await tell("calibrate", () => ipc.hardware.calibrate(fans));
}
