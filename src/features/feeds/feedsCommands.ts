/** Palette commands of the news feeds. Imported for its side effect by the main shell. */
import { RefreshCw } from "lucide-react";
import { refreshFeeds, useFeeds } from "@/app/feeds";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";
import { getT } from "@/i18n";

registerCommandProvider("feeds", () => {
  const feeds = useFeeds.getState().feeds;
  if (!feeds || feeds.length === 0) return [];
  const t = getT();
  return [
    {
      id: "feeds:refresh",
      title: t.feeds.commands.refresh,
      group: t.shell.pages.feeds,
      icon: RefreshCw,
      keywords: t.feeds.commands.keywords,
      perform: refreshFeeds,
    },
  ];
});
