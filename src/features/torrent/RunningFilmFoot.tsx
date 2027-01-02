import { CircleAlert, Film } from "lucide-react";
import { useCanWatch, useEpisodes, usePlayer } from "@/app/player";
import { CallButton, canOpen, goesOn, runningFoot, WatchButton } from "@/features/player";
import { useT } from "@/i18n";
import type { DownloadRef, Episodes, TorrentRow } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** How long one would wait changes with the speed. */
const ASK_EVERY_MS = 4_000;

/** What can be watched of a running download. Its card asks once, for its buttons and its last line. */
export function useRunningFilm(row: TorrentRow): { watchable: boolean; list: Episodes | null; several: boolean } {
  const watchable = useCanWatch() && row.content === "video";
  const { list } = useEpisodes({ kind: "engine", id: row.id }, { ms: ASK_EVERY_MS, fresh: row.status, off: !watchable });
  return { watchable, list, several: watchable && (list?.episodes.length ?? 0) > 1 };
}

/** The last line of a running film's or series' card: how it can be watched now, and the button. As tall whatever it says. */
export function RunningFilmFoot({ row, list, className }: { row: TorrentRow; list: Episodes | null; className?: string }) {
  const m = useT();
  const download: DownloadRef = { kind: "engine", id: row.id };
  const preparing = usePlayer((s) => s.state?.preparing ?? null);
  const foot = list === null ? null : runningFoot(list, preparing, m);
  const gone = foot?.episode.state === "missing";
  return (
    <div className={cn("flex h-10 min-w-0 items-center gap-2", className)}>
      <p className={cn("flex min-w-0 flex-1 items-center gap-1.5 text-[12px] leading-[18px]", gone ? "text-warning" : "text-muted-foreground")}>
        {foot === null ? null : (
          <>
            {gone ? <CircleAlert className="size-3.5 shrink-0" aria-hidden /> : <Film className="size-3.5 shrink-0 text-faint" aria-hidden />}
            <span className="line-clamp-2 min-w-0 text-pretty tabular-nums" title={foot.text}>
              {foot.text}
            </span>
          </>
        )}
      </p>
      {foot === null ? null : <CallButton download={download} episode={foot.episode} />}
      <WatchButton download={download} id={foot?.episode.id ?? null} goesOn={foot !== null && goesOn(foot.episode)} disabled={foot === null || !canOpen(foot.episode)} />
    </div>
  );
}
