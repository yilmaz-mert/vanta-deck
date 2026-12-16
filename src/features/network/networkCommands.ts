/** Palette commands of the network page. Imported for its side effect by the main shell. */
import { Globe, Play, ShieldCheck, Square, Timer } from "lucide-react";
import { useServices } from "@/app/network-services";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";
import { startDpi, stopDpi } from "./dpi-store";
import { openNetwork, probeDns } from "./network-store";

registerCommandProvider("network", () => {
  const m = getT();
  const t = m.network;
  const group = m.shell.pages["network-fan"];
  const dpi = useServices.getState().services?.dpi.state;
  return [
    {
      id: "network:dns",
      title: t.commands.dns,
      group,
      icon: Globe,
      keywords: t.commands.dnsKeywords,
      perform: () => openNetwork("dns"),
    },
    {
      id: "network:probe",
      title: t.commands.probe,
      group,
      icon: Timer,
      keywords: t.commands.probeKeywords,
      perform: () => {
        openNetwork("dns");
        void probeDns();
      },
    },
    {
      id: "network:dpi",
      title: t.commands.dpi,
      group,
      icon: ShieldCheck,
      keywords: t.commands.dpiKeywords,
      perform: () => openNetwork("dpi"),
    },
    // Only what applies now; the page opens along, where a question or a failure shows.
    ...(dpi === "stopped" || dpi === "error"
      ? [{ id: "network:dpi-start", title: t.commands.dpiStart, group, icon: Play, keywords: t.commands.dpiKeywords, perform: () => (openNetwork("dpi"), void startDpi()) }]
      : dpi === "running"
        ? [{ id: "network:dpi-stop", title: t.commands.dpiStop, group, icon: Square, keywords: t.commands.dpiKeywords, perform: () => (openNetwork("dpi"), void stopDpi()) }]
        : []),
  ];
});
