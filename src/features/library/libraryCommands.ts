/**
 * Library palette commands: "Oyna: <Ad>" / "Detay: <Ad>" for every game plus
 * scan/add. Imported for its side effect by the main shell.
 */
import { FilePlus2, FolderSearch, Gamepad2, Play } from "lucide-react";
import { compareRecent, launchGame, pickAndScan, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";
import { useLibraryView } from "./library-view";

registerCommandProvider("library", () => {
  const { games, running, load } = useLibrary.getState();
  if (load === "offline") return [];
  const t = getT().library;
  const c = t.commands;

  const actions = [
    {
      id: "library:scan",
      title: t.scanFolder,
      group: c.group,
      icon: FolderSearch,
      keywords: c.scanKeywords,
      perform: pickAndScan,
    },
    {
      id: "library:add",
      title: t.addGame,
      group: c.group,
      icon: FilePlus2,
      keywords: c.addKeywords,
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
            title: c.play(game.title),
            group: c.games,
            icon: Play,
            keywords: c.playKeywords,
            perform: () => launchGame(game),
          },
        ]),
    {
      id: `game:detail:${game.id}`,
      title: c.detail(game.title),
      group: c.games,
      icon: Gamepad2,
      keywords: c.detailKeywords,
      perform: () => useUiStore.getState().openGame(game.id),
    },
  ]);

  return [...gameCommands, ...actions];
});
