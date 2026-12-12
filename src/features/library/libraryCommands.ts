/**
 * Library palette commands: "Oyna: <Ad>" / "Detay: <Ad>" for every game plus
 * scan/add. Imported for its side effect by the main shell.
 */
import { FilePlus2, FolderSearch, Gamepad2, Play } from "lucide-react";
import { compareRecent, launchGame, pickAndScan, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { useLibraryView } from "./library-view";

registerCommandProvider("library", () => {
  const { games, running, load } = useLibrary.getState();
  if (load === "offline") return [];

  const actions = [
    {
      id: "library:scan",
      title: "Klasör tara",
      group: "Kütüphane",
      icon: FolderSearch,
      keywords: ["oyun", "tara", "scan", "ekle"],
      perform: pickAndScan,
    },
    {
      id: "library:add",
      title: "Oyun ekle",
      group: "Kütüphane",
      icon: FilePlus2,
      keywords: ["exe", "manuel", "add"],
      perform: () => {
        useUiStore.getState().navigate("library");
        useLibraryView.getState().setAddOpen(true);
      },
    },
  ];

  // Recently played first so the likeliest targets top the unfiltered list.
  const ordered = [...games].sort(compareRecent);
  const gameCommands = ordered.flatMap((game) => [
    ...(game.id in running
      ? []
      : [
          {
            id: `game:play:${game.id}`,
            title: `Oyna: ${game.title}`,
            group: "Oyunlar",
            icon: Play,
            keywords: ["oyna", "başlat", "play"],
            perform: () => launchGame(game),
          },
        ]),
    {
      id: `game:detail:${game.id}`,
      title: `Detay: ${game.title}`,
      group: "Oyunlar",
      icon: Gamepad2,
      keywords: ["detay", "aç", "sayfa"],
      perform: () => useUiStore.getState().openGame(game.id),
    },
  ]);

  return [...gameCommands, ...actions];
});
