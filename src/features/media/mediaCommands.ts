/** Palette commands of the films and series: "Aç: <Ad>" and "İzle: <Ad>" for every title. Imported for its side effect by the main shell. */
import { Clapperboard, Play } from "lucide-react";
import { useMedia, watchTitle } from "@/app/media";
import { usePlayer } from "@/app/player";
import { useUiStore } from "@/app/ui-store";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";

registerCommandProvider("media", () => {
  const titles = useMedia.getState().titles ?? [];
  const c = getT().media.commands;
  const canWatch = usePlayer.getState().state?.available === true;
  // Found by searching only: the palette starts with the games, as before.
  return titles.flatMap((title) => [
    {
      id: `media:open:${title.id}`,
      title: c.open(title.name),
      group: c.group,
      icon: Clapperboard,
      keywords: [...title.names, ...c.openKeywords],
      whenEmpty: "hidden" as const,
      perform: () => useUiStore.getState().openTitle(title.id),
    },
    ...(canWatch && title.upNext !== null
      ? [{ id: `media:watch:${title.id}`, title: c.watch(title.name), group: c.group, icon: Play, keywords: [...title.names, ...c.watchKeywords], whenEmpty: "hidden" as const, perform: () => watchTitle(title) }]
      : []),
  ]);
});
