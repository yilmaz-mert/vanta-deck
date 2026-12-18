/** Palette commands of game mode (Step 16.16). Imported for its side effect by the main shell. */
import { Gamepad2, Settings2 } from "lucide-react";
import { setGameMode, useGameMode } from "@/app/game-mode";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";

registerCommandProvider("game-mode", () => {
  const t = getT().gameMode;
  const view = useGameMode.getState().view;
  if (!view) return [];
  const group = t.title;
  return [
    {
      id: "game-mode:switch",
      title: view.on ? t.commands.turnOff : t.commands.turnOn,
      group,
      icon: Gamepad2,
      keywords: t.commands.keywords,
      perform: () => setGameMode(!view.on),
    },
    {
      id: "game-mode:settings",
      title: t.commands.settings,
      group,
      icon: Settings2,
      keywords: t.commands.keywords,
      perform: () => useUiStore.getState().openSettings("library", "game-mode"),
    },
  ];
});
