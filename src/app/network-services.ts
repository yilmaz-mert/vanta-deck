/**
 * Whether the network module's service (the DPI engine) is installed and
 * running: one word, for the page's tabs, the overview and the tray widget.
 * Every window has its own copy. The hardware service has its own store
 * (`app/hardware.ts`).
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
  useServices.setState({ services: { dpi } });
}
