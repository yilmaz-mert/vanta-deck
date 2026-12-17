/**
 * State of the DPI engine tab. Kept outside the page: an installation waits
 * for a UAC prompt and a profile search takes twenty seconds, and neither is
 * lost when the user looks at another page meanwhile.
 */
import { useEffect } from "react";
import { create } from "zustand";
import { noteDpiStatus } from "@/app/network-services";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import {
  type DpiAccessReport,
  type DpiDomainEdit,
  type DpiLearnedAction,
  type DpiProfileSearch,
  type DpiSettings,
  type DpiState,
  type DpiTier,
  errorMessage,
  IpcCallError,
  ipc,
} from "@/lib/tauri";
import { canRepair, domainOf, merge } from "./dpi-view";

export type DpiAction = "install" | "uninstall" | "start" | "stop" | "settings" | "domain" | "test" | "search";

interface DpiStore {
  /** `null` until read. */
  state: DpiState | null;
  loadError: string | null;
  /** One thing at a time; Rust refuses a second one too. */
  busy: DpiAction | null;
  /** Why installing, starting, stopping or removing failed: stays until the next try. */
  failure: { title: string; message: string; repair: boolean } | null;
  /** The open question. */
  asking: "conflict" | "uninstall" | null;
  access: DpiAccessReport | null;
  search: DpiProfileSearch | null;
  ask: (question: DpiStore["asking"]) => void;
  /** Puts the last test's or search's result away. */
  dismissResult: () => void;
}

export const useDpi = create<DpiStore>()((set) => ({
  state: null,
  loadError: null,
  busy: null,
  failure: null,
  asking: null,
  access: null,
  search: null,
  ask: (asking) => set({ asking }),
  dismissResult: () => set({ access: null, search: null }),
}));

/** Counts changes: an answer asked for before one is older than it. */
let changes = 0;

function accept(next: DpiState): void {
  useDpi.setState((s) => ({ state: merge(s.state, next), loadError: null }));
  noteDpiStatus(next.status);
}

export async function loadDpi(): Promise<void> {
  const before = changes;
  try {
    const next = await ipc.network.dpiState();
    if (before === changes) accept(next);
  } catch (e) {
    if (before === changes) useDpi.setState({ loadError: errorMessage(e) });
  }
}

const LIVE_MS = 2000;
const BACKGROUND_MS = 10_000;

/** Live numbers while the tab is on screen; rarely while the window is not the one in use, never while it is hidden. */
export function useLiveDpi(): void {
  useEffect(() => {
    let left = false;
    let timer = 0;
    const look = async () => {
      await loadDpi();
      // Also the timer of a look that began meanwhile: one is enough.
      window.clearTimeout(timer);
      if (!left && !document.hidden) timer = window.setTimeout(() => void look(), document.hasFocus() ? LIVE_MS : BACKGROUND_MS);
    };
    const onFocus = () => {
      window.clearTimeout(timer);
      void look();
    };
    const onVisibility = () => {
      if (document.hidden) window.clearTimeout(timer);
      else onFocus();
    };
    void look();
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      left = true;
      window.clearTimeout(timer);
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);
}

/** The state while the component is on screen, without the live numbers. */
export function useFreshDpi(): void {
  useEffect(() => {
    const look = () => void loadDpi();
    look();
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, []);
}

/** Failures that stay on the page; the others are a passing notice. */
const LASTING: readonly DpiAction[] = ["install", "uninstall", "start", "stop"];

/** Runs one action; `false` when it did not happen. */
async function run(action: DpiAction, title: string, work: () => Promise<void>): Promise<boolean> {
  if (useDpi.getState().busy !== null) return false;
  useDpi.setState({ busy: action, failure: null });
  changes++;
  let done = false;
  try {
    await work();
    done = true;
  } catch (e) {
    const code = e instanceof IpcCallError ? e.coded?.code : undefined;
    if (e instanceof IpcCallError && e.kind === "elevationCancelled") {
      const t = getT().network.dns.notices;
      notify({ tone: "info", title: t.declined, message: t.declinedHint });
    } else if (code === "dpi.conflict") {
      useDpi.setState({ asking: "conflict" });
    } else if (LASTING.includes(action) || canRepair(code)) {
      useDpi.setState({ failure: { title, message: errorMessage(e), repair: action !== "install" && canRepair(code) } });
    } else {
      notify({ tone: "error", title, message: errorMessage(e) });
    }
  } finally {
    changes++;
    useDpi.setState({ busy: null });
  }
  // What stopped half way may have changed something: show what is.
  if (!done) await loadDpi();
  return done;
}

/** Installs, repairs or updates; Windows asks for administrator approval once. */
export async function installDpi(): Promise<void> {
  const t = getT().network.dpi.notices;
  const first = useDpi.getState().state?.status.state === "notInstalled";
  const done = await run("install", first ? t.installFailed : t.repairFailed, async () => accept(await ipc.network.installDpi()));
  if (done) notify({ tone: "success", title: first ? t.installed : t.repaired, message: first ? t.installedHint : undefined });
}

export async function uninstallDpi(): Promise<void> {
  const t = getT().network.dpi.notices;
  useDpi.setState({ asking: null });
  const done = await run("uninstall", t.uninstallFailed, async () => {
    const { driverLeft } = await ipc.network.uninstallDpi();
    useDpi.setState({ access: null, search: null });
    notify({ tone: "success", title: t.uninstalled, message: driverLeft ? t.driverLeft : undefined });
  });
  if (done) await loadDpi();
}

/** Asks first while another tool of the kind runs. */
export async function startDpi(despiteOthers = false): Promise<void> {
  const others = useDpi.getState().state?.conflictingProcesses.length ?? 0;
  if (others > 0 && !despiteOthers) {
    useDpi.setState({ asking: "conflict" });
    return;
  }
  useDpi.setState({ asking: null });
  const done = await run("start", getT().network.dpi.notices.startFailed, async () => accept(await ipc.network.startDpi(despiteOthers)));
  if (done) useDpi.setState({ access: null });
}

export async function stopDpi(): Promise<void> {
  const done = await run("stop", getT().network.dpi.notices.stopFailed, async () => accept(await ipc.network.stopDpi()));
  if (done) useDpi.setState({ access: null, search: null });
}

export async function changeSettings(patch: Partial<DpiSettings>): Promise<void> {
  const current = useDpi.getState().state?.settings;
  if (!current) return;
  await run("settings", getT().network.dpi.notices.settingsFailed, async () => accept(await ipc.network.updateDpi({ ...current, ...patch })));
}

/** Adds what was typed; the refusal to show at the field, or `null`. */
export async function addDomain(typed: string, tier: DpiTier): Promise<string | null> {
  const domain = domainOf(typed);
  if (domain === null) return getT().errors.dpi.domainInvalid;
  if (useDpi.getState().busy !== null) return getT().errors.dpi.busy;
  let refused: string | null = null;
  await run("domain", getT().network.dpi.notices.listFailed, async () => {
    try {
      accept(await ipc.network.setDpiDomain(domain, tier, "add"));
    } catch (e) {
      const code = e instanceof IpcCallError ? e.coded?.code : undefined;
      if (!code?.startsWith("dpi.domain")) throw e;
      refused = errorMessage(e);
    }
  });
  return refused;
}

export async function editDomain(domain: string, tier: DpiTier, edit: Exclude<DpiDomainEdit, "add">): Promise<void> {
  await run("domain", getT().network.dpi.notices.listFailed, async () => accept(await ipc.network.setDpiDomain(domain, tier, edit)));
}

export async function manageLearned(domain: string, action: DpiLearnedAction): Promise<void> {
  await run("domain", getT().network.dpi.notices.listFailed, async () => accept(await ipc.network.manageLearned(domain, action)));
}

/** Discord and Steam, once each. */
export async function testAccess(): Promise<void> {
  await run("test", getT().network.dpi.notices.testFailed, async () => useDpi.setState({ access: await ipc.network.testDpiAccess(), search: null }));
}

export async function findBestProfile(): Promise<void> {
  await run("search", getT().network.dpi.notices.testFailed, async () => useDpi.setState({ search: await ipc.network.findBestDpiProfile(), access: null }));
}
