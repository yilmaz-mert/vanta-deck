/**
 * Whether the Phase 3 components (the DPI engine, later the fan service) are
 * installed and running: one word each, for the page's tabs, the overview and
 * the tray widget. Every window has its own copy.
 */
import { create } from "zustand";
import { ipc, type NetworkServices, type ServiceStatus } from "@/lib/tauri";

/** `null` until read. */
export const useServices = create<{ services: NetworkServices | null }>()(() => ({ services: null }));

export async function loadServices(): Promise<void> {
  try {
    useServices.setState({ services: await ipc.network.serviceStatus() });
  } catch (e) {
    console.error("service status failed", e);
  }
}

/** The DPI page reads the same status with everything else: no second question. */
export function noteDpiStatus(dpi: ServiceStatus): void {
  useServices.setState((s) => ({ services: { dpi, fan: s.services?.fan ?? { state: "notInstalled" } } }));
}
