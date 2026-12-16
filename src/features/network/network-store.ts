/**
 * State of the Network & fans page. Kept outside the page: a change waits for
 * a UAC prompt and a speed test takes a second, and neither is lost when the
 * user looks at another page meanwhile.
 */
import { create } from "zustand";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { getT } from "@/i18n";
import { type DnsChange, type DnsProfileId, type DnsState, errorMessage, IpcCallError, ipc, type NetworkServices, type ProbeReport } from "@/lib/tauri";
import { type CustomForm, customInput, EMPTY_FORM, formOf, refusedField } from "./dns-view";

export type NetworkTab = "dns" | "dpi" | "fans";
export const NETWORK_TABS: readonly NetworkTab[] = ["dns", "dpi", "fans"];

interface NetworkState {
  tab: NetworkTab;
  dns: DnsState | null;
  loading: boolean;
  /** Why the settings could not be read. */
  loadError: string | null;
  /** The picked adapter's GUID; `null` = the first one. */
  adapter: string | null;
  /** The picked card; `null` = what the adapter uses. */
  profile: DnsProfileId | null;
  form: CustomForm;
  /** A refusal that belongs to a field of the custom form. */
  formError: { field: "ipv4" | "ipv6" | "doh"; message: string } | null;
  changing: "apply" | "reset" | null;
  /** Something the last change left to know; gone with the next one. */
  warning: "noAnswer" | "ipv6Skipped" | null;
  probe: ProbeReport | null;
  probing: boolean;
  /** `null` until read. */
  services: NetworkServices | null;
  setTab: (tab: NetworkTab) => void;
  pickAdapter: (guid: string) => void;
  pickProfile: (id: DnsProfileId) => void;
  editForm: (patch: Partial<CustomForm>) => void;
}

export const useNetwork = create<NetworkState>()((set) => ({
  tab: "dns",
  dns: null,
  loading: false,
  loadError: null,
  adapter: null,
  profile: null,
  form: EMPTY_FORM,
  formError: null,
  changing: null,
  warning: null,
  probe: null,
  probing: false,
  services: null,
  setTab: (tab) => set({ tab }),
  pickAdapter: (adapter) => set({ adapter, profile: null, warning: null }),
  pickProfile: (profile) => set({ profile, formError: null }),
  editForm: (patch) => set((s) => ({ form: { ...s.form, ...patch }, formError: null })),
}));

/** A new state from Rust; the stored custom servers fill a form nobody has typed in yet. */
function accept(dns: DnsState): void {
  useNetwork.setState((s) => ({ dns, loadError: null, form: s.form === EMPTY_FORM ? formOf(dns.custom) : s.form }));
}

/** Reads the adapters again (no admin rights, nothing changes). */
export async function loadDns(): Promise<void> {
  const { loading, changing } = useNetwork.getState();
  if (loading || changing !== null) return;
  useNetwork.setState({ loading: true });
  try {
    accept(await ipc.network.dnsState());
  } catch (e) {
    useNetwork.setState({ loadError: errorMessage(e) });
  } finally {
    useNetwork.setState({ loading: false });
  }
}

export async function loadServices(): Promise<void> {
  try {
    useNetwork.setState({ services: await ipc.network.serviceStatus() });
  } catch (e) {
    console.error("service status failed", e);
  }
}

async function change(kind: "apply" | "reset", run: () => Promise<DnsChange>, failure: string, done: (change: DnsChange) => void): Promise<void> {
  if (useNetwork.getState().changing !== null) return;
  useNetwork.setState({ changing: kind, warning: null, formError: null });
  let failed = false;
  try {
    const result = await run();
    accept(result.state);
    useNetwork.setState({ profile: null, warning: !result.resolves ? "noAnswer" : !result.ipv6Applied ? "ipv6Skipped" : null });
    done(result);
  } catch (e) {
    const t = getT().network.dns.notices;
    const field = e instanceof IpcCallError ? refusedField(e.coded?.code) : null;
    if (field !== null) {
      useNetwork.setState({ formError: { field, message: errorMessage(e) } });
    } else if (e instanceof IpcCallError && e.kind === "elevationCancelled") {
      notify({ tone: "info", title: t.declined, message: t.declinedHint });
    } else {
      notify({ tone: "error", title: failure, message: errorMessage(e) });
      failed = true;
    }
  } finally {
    useNetwork.setState({ changing: null });
  }
  // A script that stopped half way may have changed something: show what is.
  if (failed) void loadDns();
}

/** Puts `profile` on the adapter; Windows asks for administrator approval. */
export async function applyDns(interfaceIndex: number, profile: DnsProfileId): Promise<void> {
  const t = getT().network.dns;
  const custom = profile === "custom" ? customInput(useNetwork.getState().form) : null;
  await change(
    "apply",
    () => ipc.network.applyDns(interfaceIndex, profile, custom),
    t.notices.applyFailed,
    (result) => {
      const title = t.notices.applied(t.profiles[profile].name);
      notify(result.resolves ? { tone: "success", title } : { tone: "error", title: t.notices.noAnswer, message: t.notices.noAnswerHint });
    },
  );
}

/** Back to automatic DNS on the adapter; Windows asks for administrator approval. */
export async function resetDns(interfaceIndex: number): Promise<void> {
  const t = getT().network.dns.notices;
  await change(
    "reset",
    () => ipc.network.resetDns(interfaceIndex),
    t.resetFailed,
    (result) => notify(result.restoredStatic ? { tone: "success", title: t.restored, message: t.restoredHint } : { tone: "success", title: t.reset }),
  );
}

export async function probeDns(): Promise<void> {
  if (useNetwork.getState().probing) return;
  useNetwork.setState({ probing: true });
  try {
    useNetwork.setState({ probe: await ipc.network.probeDns() });
  } catch (e) {
    notify({ tone: "error", title: getT().network.dns.probeFailed, message: errorMessage(e) });
  } finally {
    useNetwork.setState({ probing: false });
  }
}

/** Shows the page on `tab`. */
export function openNetwork(tab: NetworkTab): void {
  useNetwork.getState().setTab(tab);
  useUiStore.getState().navigate("network-fan");
}
