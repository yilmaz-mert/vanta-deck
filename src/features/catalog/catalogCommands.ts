/** Palette command of the game catalogs. Imported for its side effect by the main shell. */
import { RefreshCw } from "lucide-react";
import { refreshCatalog, useCatalog } from "@/app/catalog";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";

registerCommandProvider("catalog", () => {
  const sources = useCatalog.getState().sources;
  if (!sources || sources.length === 0) return [];
  const t = getT();
  return [
    {
      id: "catalog:refresh",
      title: t.catalog.commands.refresh,
      group: t.shell.pages.catalog,
      icon: RefreshCw,
      keywords: t.catalog.commands.keywords,
      perform: () => refreshCatalog(),
    },
  ];
});
