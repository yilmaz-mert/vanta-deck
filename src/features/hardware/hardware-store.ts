/**
 * What the user does on the hardware page. Kept outside the page: an
 * installation downloads and waits for a UAC prompt, and is not lost when the
 * user looks at another page meanwhile. Measurements and the service's state
 * are in `app/hardware.ts`.
 *
 * Profiles and fan settings are saved without waiting (`fan-saver.ts`): the
 * page shows {@link useShownHardware}, Rust's state with what is still under
 * way on it.
 */
import { useMemo } from "react";
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { acceptHardware, loadHardware, useHardware } from "@/app/hardware";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { errorMessage, type FanChanges, type HardwareState, type HardwareTelemetry, IpcCallError, ipc } from "@/lib/tauri";
import { createSaver, type FanHistory, NOTHING_UNSAVED, remembered, sameSettings, takeBack, type Unsaved, withUnsaved } from "./fan-saver";
import { BOOST_SECONDS, canRepair, type FanRow, fanRows, firstFan, inOrder, moveFan, orderToSave, profileOf } from "./hardware-view";

/** One at a time; Rust refuses a second one too. */
export type ServiceAction = "install" | "uninstall" | "start" | "stop" | "boot";

/** Passes by itself; the measurements show it. */
export type FanAction = "boost" | "identify" | "calibrate" | "label" | "protect";

interface HardwarePageStore {
  busy: ServiceAction | null;
  telling: FanAction | null;
  /** Why something about the service failed: stays until the next try. */
  failure: { title: string; message: string; repair: boolean } | null;
  /** The open question. */
  asking: { what: "uninstall" } | { what: "calibrate"; fans: string[] } | { what: "copy"; fan: string } | null;
  /** The fan whose settings are shown; `null` = the first one. */
  selected: string | null;
  showHidden: boolean;
  /** The list as it lies under the user's hand, until Rust has it. */
  order: string[] | null;
  /** The user is moving fans, and a moment after: only then do cards glide (`FanList`). */
  arranging: boolean;
  /** The fan moved last, for screen readers. */
  placed: { fan: string; place: number; count: number } | null;
  unsaved: Unsaved;
  /** Of this session, by profile. */
  history: Partial<Record<string, FanHistory>>;
  /** A fan of the last "back to default", by profile: undoing it undoes all of it. */
  reset: Partial<Record<string, string>>;
  ask: (asking: HardwarePageStore["asking"]) => void;
  select: (fan: string | null) => void;
  setShowHidden: (on: boolean) => void;
}

export const useHardwarePage = create<HardwarePageStore>()((set) => ({
  busy: null,
  telling: null,
  failure: null,
  asking: null,
  selected: null,
  showHidden: false,
  order: null,
  arranging: false,
  placed: null,
  unsaved: NOTHING_UNSAVED,
  history: {},
  reset: {},
  ask: (asking) => set({ asking }),
  select: (selected) => set({ selected }),
  setShowHidden: (showHidden) => set({ showHidden }),
}));

// ── Reading ───────────────────────────────────────────────────────────────

const shown = (state: HardwareState | null, unsaved: Unsaved): HardwareState | null => (state === null ? null : withUnsaved(state, unsaved));

/** What the page shows. The same object until something is changed. */
export function useShownHardware(): HardwareState | null {
  const state = useHardware((s) => s.state);
  const unsaved = useHardwarePage((s) => s.unsaved);
  return useMemo(() => shown(state, unsaved), [state, unsaved]);
}

/** Reads the latest second. The component is drawn again only when what it reads (a value, or an object of values) differs. */
export function useLive<T>(read: (telemetry: HardwareTelemetry | null) => T): T {
  return useHardware(useShallow((s) => read(s.telemetry)));
}

// ── The service ───────────────────────────────────────────────────────────

/** `lasting`: stays on the page; otherwise a passing notice, unless a repair can help. */
function report(title: string, error: unknown, { lasting = false, repairs = true } = {}): void {
  const code = error instanceof IpcCallError ? error.coded?.code : undefined;
  if (error instanceof IpcCallError && error.kind === "elevationCancelled") {
    const t = getT().network.dns.notices;
    notify({ tone: "info", title: t.declined, message: t.declinedHint });
  } else if (lasting || canRepair(code)) {
    useHardwarePage.setState({ failure: { title, message: errorMessage(error), repair: repairs && canRepair(code) } });
  } else {
    notify({ tone: "error", title, message: errorMessage(error) });
  }
  // What stopped half way may have changed something: show what is.
  void loadHardware();
}

/** Runs one action; `false` when it did not happen. */
async function run(action: ServiceAction, title: string, work: () => Promise<void>): Promise<boolean> {
  if (useHardwarePage.getState().busy !== null) return false;
  useHardwarePage.setState({ busy: action, failure: null });
  try {
    await work();
    return true;
  } catch (e) {
    report(title, e, { lasting: true, repairs: action !== "install" });
    return false;
  } finally {
    useHardwarePage.setState({ busy: null });
  }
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

/** Windows asks for administrator approval. */
export const setStartOnBoot = (on: boolean) => run("boot", getT().hardware.notices.bootFailed, async () => acceptHardware(await ipc.hardware.setStartOnBoot(on)));

// ── Profiles and fans ─────────────────────────────────────────────────────

const saver = createSaver({
  send: (job) => (job.what === "profile" ? ipc.hardware.setProfile(job.profile) : ipc.hardware.setFans(job.profile, job.changes)),
  saved: acceptHardware,
  failed: (job, error) => {
    const t = getT().hardware.notices;
    report(job.what === "profile" ? t.profileFailed : t.fanFailed, error);
  },
  show: (unsaved) => useHardwarePage.setState({ unsaved }),
});

export const setProfile = (profile: string): void => saver.setProfile(profile);

let changeNumber = 0;

const shownProfile = (id: string) => {
  const state = shown(useHardware.getState().state, useHardwarePage.getState().unsaved);
  return state === null ? null : profileOf(state, id);
};

/** One change, however many fans it touches: saved together and undone together. `null`: as the profile's other fans. */
export function setFans(profileId: string, changes: FanChanges): void {
  const profile = shownProfile(profileId);
  if (profile === null) return;
  const real = Object.fromEntries(Object.entries(changes).filter(([fan, settings]) => !sameSettings(settings, profile.fans[fan] ?? null)));
  if (Object.keys(real).length === 0) return;
  changeNumber++;
  useHardwarePage.setState((s) => ({ history: { ...s.history, [profileId]: remembered(s.history[profileId] ?? {}, profile, real, changeNumber) } }));
  saver.setFans(profileId, real);
}

/** Whether {@link undoFan} would change something. */
export function canUndo(state: HardwareState, history: FanHistory | undefined, fan: string): boolean {
  const profile = profileOf(state, state.activeProfile);
  return profile !== null && history !== undefined && takeBack(history, profile, fan) !== null;
}

export function undoFan(profileId: string, fan: string): void {
  const profile = shownProfile(profileId);
  const step = profile === null ? null : takeBack(useHardwarePage.getState().history[profileId] ?? {}, profile, fan);
  if (step === null) return;
  useHardwarePage.setState((s) => ({ history: { ...s.history, [profileId]: step.history } }));
  saver.setFans(profileId, step.changes);
}

/** Every fan of a profile follows its shared setting again. */
export function resetProfile(profileId: string): void {
  const fans = Object.keys(shownProfile(profileId)?.fans ?? {});
  useHardwarePage.setState((s) => ({ reset: { ...s.reset, [profileId]: fans[0] } }));
  setFans(profileId, Object.fromEntries(fans.map((fan) => [fan, null])));
}

// ── The list's order ──────────────────────────────────────────────────────

function listed(): readonly FanRow[] {
  const { state: real, sockets } = useHardware.getState();
  const { unsaved, order } = useHardwarePage.getState();
  const state = shown(real, unsaved);
  return state === null ? [] : inOrder(fanRows(state, sockets), order);
}

/** A fan is held: from now until it is let go, a new order is the user's. */
let dragging = false;

export function holdFan(): void {
  dragging = true;
}

/** While a fan is dragged: only the page knows. The fan that is shown stays the same one, also when nobody picked it. */
export function dragFans(order: string[]): void {
  window.clearTimeout(settleTimer);
  useHardwarePage.setState((s) => ({ order, arranging: true, selected: s.selected ?? firstFan(listed())?.id ?? null }));
  // The last glide after the fan was let go may still reorder: saved like a drop, so `arranging` ends.
  if (!dragging) void saveOrder();
}

/** Long enough for the last glide to end. */
const SETTLE_MS = 600;
let settleTimer = 0;

/** Cards glide no more once the last glide has ended. */
function settleSoon(): void {
  window.clearTimeout(settleTimer);
  settleTimer = window.setTimeout(() => useHardwarePage.setState({ arranging: false }), SETTLE_MS);
}

/**
 * The page opened or closed: nothing is being arranged. A card that was left
 * gliding would slide in from wherever it was measured as the page opened.
 */
export function settleNow(): void {
  dragging = false;
  window.clearTimeout(settleTimer);
  if (useHardwarePage.getState().arranging) useHardwarePage.setState({ arranging: false });
}

/** Where the fan was let go. */
export function dropFan(fan: string): void {
  dragging = false;
  // Let go where it was: nothing to save, and nothing glides any more.
  if (useHardwarePage.getState().order === null) return settleSoon();
  const seen = listed().filter((row) => useHardwarePage.getState().showHidden || !row.hidden);
  useHardwarePage.setState({ placed: { fan, place: seen.findIndex((row) => row.id === fan) + 1, count: seen.length } });
  void saveOrder();
}

/** One place back (-1) or on (1). */
export function stepFan(fan: string, by: -1 | 1): void {
  const order = moveFan(listed(), fan, by, useHardwarePage.getState().showHidden);
  if (order === null) return;
  dragFans(order);
  dropFan(fan);
}

let savingOrder = false;

/** One after the other: what is moved meanwhile is saved next, and only the last of it. */
async function saveOrder(): Promise<void> {
  if (savingOrder) return;
  savingOrder = true;
  try {
    let saved: string[] | null = null;
    for (let order = useHardwarePage.getState().order; order !== saved; order = useHardwarePage.getState().order) {
      saved = order;
      acceptHardware(await ipc.hardware.setFanOrder(orderToSave(listed())));
    }
  } catch (e) {
    report(getT().hardware.notices.orderFailed, e);
  } finally {
    savingOrder = false;
    useHardwarePage.setState({ order: null });
    settleSoon();
  }
}

// ── What passes by itself ─────────────────────────────────────────────────

/** A second press while the first is under way does nothing. */
async function tell(action: FanAction, title: string, work: () => Promise<unknown>): Promise<void> {
  if (useHardwarePage.getState().telling !== null) return;
  useHardwarePage.setState({ telling: action });
  try {
    await work();
  } catch (e) {
    report(title, e);
  } finally {
    useHardwarePage.setState({ telling: null });
  }
}

export const setFanLabel = (fan: string, name: string | null, hidden: boolean) =>
  tell("label", getT().hardware.notices.labelFailed, async () => acceptHardware(await ipc.hardware.setFanLabel(fan, name, hidden)));

export const setFanProtected = (fan: string, on: boolean) =>
  tell("protect", getT().hardware.notices.protectFailed, async () => acceptHardware(await ipc.hardware.setFanProtected(fan, on)));

export const boost = (on: boolean) => tell("boost", getT().hardware.notices.commandFailed, () => ipc.hardware.boost(on ? BOOST_SECONDS : 0));

export const identifyFan = (fan: string) => tell("identify", getT().hardware.notices.commandFailed, () => ipc.hardware.identifyFan(fan));

/** An empty list ends the running one. */
export function calibrate(fans: string[]): Promise<void> {
  useHardwarePage.setState({ asking: null });
  return tell("calibrate", getT().hardware.notices.commandFailed, () => ipc.hardware.calibrate(fans));
}
