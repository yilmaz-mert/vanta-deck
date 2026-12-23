import type { StatusTone } from "@/components/ui/status-dot";
import type { ServiceStatus } from "@/lib/tauri";

/** The dot of a system service (DPI engine, hardware service) in each of its states. */
export const SERVICE_TONES: Record<ServiceStatus["state"], StatusTone> = {
  notInstalled: "idle",
  stopped: "idle",
  needsElevation: "warn",
  running: "ok",
  error: "warn",
};
