/** Palette commands of the maintenance hub. Imported for its side effect by the main shell. */
import { HardDrive, ListChecks, ScanSearch } from "lucide-react";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { openHub, requestSystemScan } from "./hub-store";

const GROUP = "Bakım & Otomasyon";

registerCommandProvider("maintenance", () => [
  {
    id: "maintenance:storage",
    title: "Depolama analizini aç",
    group: GROUP,
    icon: HardDrive,
    keywords: ["disk", "sürücü", "boyut", "yer", "storage"],
    perform: () => openHub("storage"),
  },
  {
    id: "maintenance:scan",
    title: "Sistemi tara",
    group: GROUP,
    icon: ScanSearch,
    keywords: ["visual c++", ".net", "directx", "önbellek", "temizlik", "bakım"],
    perform: requestSystemScan,
  },
  {
    id: "maintenance:automation",
    title: "Otomasyon kuralları",
    group: GROUP,
    icon: ListChecks,
    keywords: ["oyun modu", "güç planı", "kural", "otomasyon"],
    perform: () => openHub("automation"),
  },
]);
