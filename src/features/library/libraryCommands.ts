/**
 * Library palette commands: "Oyna: <Ad>" / "Detay: <Ad>" for every game plus
 * scan/add. Imported for its side effect by the main shell.
 */
import { CircleCheck, CirclePause, CirclePlay, FilePlus2, FolderSearch, Gamepad2, type LucideIcon, Play } from "lucide-react";
import { byRecent, launchGame, mutateGame, pickAndScan, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";
import { ipc, type PlayState } from "@/lib/tauri";
import { useLibraryView } from "./library-view";

/** How many games the palette starts with. */
const RECENT = 4;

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

  const ordered = [...games].sort(byRecent());
  // Before anything is typed the palette starts with these; the other rows of games are found by searching.
  const recent = new Set(ordered.filter((g) => !(g.id in running)).slice(0, RECENT).map((g) => g.id));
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
            whenEmpty: recent.has(game.id) ? ("top" as const) : ("hidden" as const),
            perform: () => launchGame(game),
          },
        ]),
    {
      id: `game:detail:${game.id}`,
      title: c.detail(game.title),
      group: c.games,
      icon: Gamepad2,
      keywords: c.detailKeywords,
      whenEmpty: "hidden" as const,
      perform: () => useUiStore.getState().openGame(game.id),
    },
  ]);

  // Game status (Step 16.19): the three lists, and marking the game whose page is open.
  const icon: Record<PlayState, LucideIcon> = { playing: CirclePlay, finished: CircleCheck, dropped: CirclePause };
  const states: PlayState[] = ["playing", "finished", "dropped"];
  const lists = states.map((s) => ({
    id: `library:state:${s}`,
    title: c.stateList[s],
    group: c.group,
    icon: icon[s],
    keywords: c.stateListKeywords,
    perform: () => {
      useUiStore.getState().navigate("library");
      useLibraryView.getState().setSort(s);
    },
  }));
  const { page, detailGameId } = useUiStore.getState();
  const open = page === "library" && detailGameId ? games.find((g) => g.id === detailGameId) : undefined;
  const marks = open
    ? states
        .filter((s) => s !== open.playState)
        .map((s) => ({
          id: `game:state:${s}:${open.id}`,
          title: c.setState(t.playState[s], open.title),
          group: c.games,
          icon: icon[s],
          keywords: c.setStateKeywords,
          perform: () => void mutateGame(t.notices.playStateFailed, () => ipc.library.setPlayState(open.id, s)),
        }))
    : [];

  // The marks stand under the recent games, so the first row means the same on every page.
  return [...gameCommands, ...marks, ...actions, ...lists];
});
