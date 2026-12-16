/** Palette commands: one per tab of Settings. Imported for its side effect by the main shell. */
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";
import { TABS } from "./settings-index";

registerCommandProvider("settings", () => {
  const t = getT().settings;
  return TABS.map(({ id, icon }) => ({
    id: `settings:${id}`,
    title: `${t.title} › ${t.tabs[id]}`,
    group: t.title,
    icon,
    perform: () => useUiStore.getState().openSettings(id),
  }));
});
