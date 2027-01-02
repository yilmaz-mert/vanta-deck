import { CircleAlert, Film } from "lucide-react";
import { openVideos, useEpisodes } from "@/app/player";
import { Button } from "@/components/ui/button";
import { cardFoot, VideosIcon, WatchButton } from "@/features/player";
import { useT } from "@/i18n";
import type { CompletedDownload, DownloadRef } from "@/lib/tauri";
import { CardFoot } from "./CardFoot";

/** The last line of a finished film's or series' card: where the user is in it, and the button that goes on there. */
export function FilmFoot({ item }: { item: CompletedDownload }) {
  const m = useT();
  const download: DownloadRef = { kind: "finished", id: item.id };
  // Every new list of downloads: a file may have been deleted outside.
  const { list } = useEpisodes(download, { fresh: item });
  // The button stands there before that is read: Rust knows best which one is next.
  const foot = list === null ? null : cardFoot(list, m);
  const listLabel = foot?.series ? m.player.episodes : m.player.videos;
  return (
    <CardFoot
      icon={foot?.warning ? <CircleAlert aria-hidden /> : <Film className="text-faint" aria-hidden />}
      warning={foot?.warning ?? false}
      actions={
        <>
          {foot?.asList ? (
            <Button size="icon" variant="ghost" aria-label={listLabel} title={listLabel} onClick={() => openVideos({ download, name: item.name })}>
              <VideosIcon />
            </Button>
          ) : null}
          {foot?.warning ? null : <WatchButton download={download} id={null} goesOn={foot?.goesOn ?? false} />}
        </>
      }
    >
      {foot?.text ?? m.player.card.ready}
    </CardFoot>
  );
}
