/** Palette commands of the network page. Imported for its side effect by the main shell. */
import { Globe, Timer } from "lucide-react";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";
import { openNetwork, probeDns } from "./network-store";

registerCommandProvider("network", () => {
  const m = getT();
  const t = m.network;
  const group = m.shell.pages["network-fan"];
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
  ];
});
