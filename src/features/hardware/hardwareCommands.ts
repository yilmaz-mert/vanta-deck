/** Palette commands of the hardware page. Imported for its side effect by the main shell. */
import { Fan, Gauge, Play, Square } from "lucide-react";
import { useHardware } from "@/app/hardware";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";
import { boost, startHardware, stopHardware } from "./hardware-store";

registerCommandProvider("hardware", () => {
  const m = getT();
  const t = m.hardware.commands;
  const group = m.shell.pages.hardware;
  const service = useHardware.getState().state?.status.state;
  const open = () => useUiStore.getState().navigate("hardware");
  // Only what applies now; the page opens along, where the result or a failure shows.
  if (service === "running") {
    return [
      { id: "hardware:boost", title: t.boost, group, icon: Gauge, keywords: t.keywords, perform: () => (open(), void boost(true)) },
      { id: "hardware:stop", title: t.stop, group, icon: Square, keywords: t.keywords, perform: () => (open(), void stopHardware()) },
    ];
  }
  if (service === "stopped" || service === "error") {
    return [{ id: "hardware:start", title: t.start, group, icon: Play, keywords: t.keywords, perform: () => (open(), void startHardware()) }];
  }
  return [{ id: "hardware:open", title: t.open, group, icon: Fan, keywords: t.keywords, perform: open }];
});
