/** Palette commands of the maintenance hub. Imported for its side effect by the main shell. */
import { HardDrive, ListChecks, ScanSearch } from "lucide-react";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";
import { openHub, requestSystemScan } from "./hub-store";

registerCommandProvider("maintenance", () => {
  const t = getT();
  const c = t.maintenance.commands;
  const GROUP = t.maintenance.title;
  return [
  {
    id: "maintenance:storage",
    title: c.storage,
    group: GROUP,
    icon: HardDrive,
    keywords: c.storageKeywords,
    perform: () => openHub("storage"),
  },
  {
    id: "maintenance:scan",
    title: c.scan,
    group: GROUP,
    icon: ScanSearch,
    keywords: c.scanKeywords,
    perform: requestSystemScan,
  },
  {
    id: "maintenance:automation",
    title: c.automation,
    group: GROUP,
    icon: ListChecks,
    keywords: c.automationKeywords,
    perform: () => openHub("automation"),
  },
  ];
});
