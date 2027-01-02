import { Bell, BellRing, ListVideo, Play } from "lucide-react";
import { useState } from "react";
import { callWhenReady, usePlayer, watch } from "@/app/player";
import { BusyButton } from "@/components/ui/busy-button";
import { Button } from "@/components/ui/button";
import { useT } from "@/i18n";
import type { DownloadRef, Episode } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { callable } from "./player-view";

/** Opens a video where it was left; `id: null` = the one that is next. As wide with both words, so that nothing beside it moves. */
export function WatchButton({ download, id, goesOn, disabled = false, className }: { download: DownloadRef; id: string | null; goesOn: boolean; disabled?: boolean; className?: string }) {
  const t = useT().player;
  // A video is known by its own id: the list calls its download by the torrent once it knows it.
  const busy = usePlayer(({ opening }) => opening !== null && (opening.id ?? null) === id && (id !== null || (opening.download.kind === download.kind && opening.download.id === download.id)));
  // Its window waits for the first picture.
  const preparing = usePlayer((s) => id !== null && s.state?.preparing === id);
  return (
    <BusyButton size="sm" className={cn("min-w-[168px]", className)} busy={busy || preparing} disabled={disabled} icon={<Play />} onClick={() => void watch({ download, ...(id === null ? {} : { id }) })}>
      {goesOn ? t.keepWatching : t.watch}
    </BusyButton>
  );
}

/** "Tell me when it is ready". It keeps its place when there is nothing to wait for. */
export function CallButton({ download, episode }: { download: DownloadRef; episode: Episode }) {
  const t = useT().player.coming;
  const [busy, setBusy] = useState(false);
  const called = episode.coming?.called ?? false;
  const label = called ? t.called : t.call;
  return (
    <Button
      size="icon"
      variant="ghost"
      className={cn(called && "text-brand hover:text-brand", !callable(episode) && "invisible")}
      aria-label={t.call}
      aria-pressed={called}
      title={label}
      disabled={busy}
      onClick={() => {
        setBusy(true);
        void callWhenReady(download, episode.id, !called).finally(() => setBusy(false));
      }}
    >
      {called ? <BellRing /> : <Bell />}
    </Button>
  );
}

/** Opens the list of a download's videos; the triangle is for watching, and in a running download for going on with it. */
export { ListVideo as VideosIcon };
