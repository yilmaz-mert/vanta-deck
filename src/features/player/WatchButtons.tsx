import { ListVideo, Play } from "lucide-react";
import { usePlayer, watch } from "@/app/player";
import { BusyButton } from "@/components/ui/busy-button";
import { useT } from "@/i18n";
import type { DownloadRef } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** Opens a video where it was left; `id: null` = the one that is next. As wide with both words, so that nothing beside it moves. */
export function WatchButton({ download, id, goesOn, disabled = false, className }: { download: DownloadRef; id: string | null; goesOn: boolean; disabled?: boolean; className?: string }) {
  const t = useT().player;
  // A video is known by its own id: the list calls its download by the torrent once it knows it.
  const busy = usePlayer(({ opening }) => opening !== null && (opening.id ?? null) === id && (id !== null || (opening.download.kind === download.kind && opening.download.id === download.id)));
  return (
    <BusyButton size="sm" className={cn("min-w-[116px]", className)} busy={busy} disabled={disabled} icon={<Play />} onClick={() => void watch({ download, ...(id === null ? {} : { id }) })}>
      {goesOn ? t.goOn : t.watch}
    </BusyButton>
  );
}

/** Opens the list of a download's videos; the triangle is for watching, and in a running download for going on with it. */
export { ListVideo as VideosIcon };
