/** Which tab of the maintenance hub shows, and palette requests into it. */
import { create } from "zustand";
import { useUiStore } from "@/app/ui-store";

export type HubTab = "storage" | "care" | "automation";

export const HUB_TABS: Record<HubTab, string> = {
  storage: "Depolama & Disk",
  care: "Bakım Merkezi",
  automation: "Otomasyon",
};

interface HubState {
  tab: HubTab;
  /** Bumped by the palette's "Sistemi tara": the care tab scans when it changes. */
  scanRequest: number;
  /** The last request the care tab ran. */
  scanHandled: number;
  /** The "new rule" dialog of the automation tab (opened from the tab strip too). */
  ruleDialog: boolean;
  setRuleDialog: (open: boolean) => void;
  setTab: (tab: HubTab) => void;
  /** True once per request: the care tab runs it and marks it handled. */
  takeScanRequest: () => boolean;
}

export const useHub = create<HubState>()((set, get) => ({
  tab: "storage",
  scanRequest: 0,
  scanHandled: 0,
  ruleDialog: false,
  setRuleDialog: (ruleDialog) => set({ ruleDialog }),
  setTab: (tab) => set({ tab }),
  takeScanRequest: () => {
    const { scanRequest, scanHandled } = get();
    if (scanRequest <= scanHandled) return false;
    set({ scanHandled: scanRequest });
    return true;
  },
}));

/** Shows the maintenance page on `tab`. */
export function openHub(tab: HubTab): void {
  useHub.getState().setTab(tab);
  useUiStore.getState().navigate("maintenance");
}

/** Opens the maintenance center and scans the system once. */
export function requestSystemScan(): void {
  useHub.setState((s) => ({ tab: "care", scanRequest: s.scanRequest + 1 }));
  useUiStore.getState().navigate("maintenance");
}
