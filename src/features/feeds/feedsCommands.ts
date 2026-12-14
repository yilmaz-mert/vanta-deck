/** Palette commands of the news feeds. Imported for its side effect by the main shell. */
import { RefreshCw } from "lucide-react";
import { refreshFeeds, useFeeds } from "@/app/feeds";
import { registerCommandProvider } from "@/features/command-palette/commandRegistry";

registerCommandProvider("feeds", () => {
  const feeds = useFeeds.getState().feeds;
  if (!feeds || feeds.length === 0) return [];
  return [
    {
      id: "feeds:refresh",
      title: "Akışları yenile",
      group: "Repack Oyunlar",
      icon: RefreshCw,
      keywords: ["haber", "rss", "feed", "yenile"],
      perform: refreshFeeds,
    },
  ];
});
