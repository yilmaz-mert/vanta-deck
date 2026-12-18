import type { Services } from "@/app/game-mode-view";
import { useHardware } from "@/app/hardware";
import { useServices } from "@/app/network-services";

/** What this window knows of the hardware service and the DPI engine (`null` = not read yet). */
export function useServicesNow(): Services {
  const status = useHardware((s) => s.state?.status.state ?? null);
  const activeProfile = useHardware((s) => s.state?.activeProfile ?? null);
  const dpi = useServices((s) => s.services?.dpi.state ?? null);
  return { hardware: status === null ? null : { status, activeProfile: activeProfile ?? "" }, dpi };
}
