import { ArrowDownToLine, Check, CircleAlert, Film, MonitorPlay, ShieldCheck } from "lucide-react";
import { useEffect, useRef } from "react";
import { closeVideos, useEpisodes, usePlayer } from "@/app/player";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Dialog, DialogBody, DialogContent } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import { formatSize } from "@/lib/format";
import type { DownloadRef, Episode } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { goesOn, placeOf } from "./player-view";
import { WatchButton } from "./WatchButtons";

/** An episode that arrives can be opened at once. */
const ASK_EVERY_MS = 4_000;

/** The videos of a download, running or finished (`openVideos`). */
export function EpisodesDialog() {
  const of = usePlayer((s) => s.videosOf);
  // Its page goes, and the question with it.
  useEffect(() => closeVideos, []);
  // What is on the screen while the window fades out.
  const last = useRef(of);
  if (of !== null) last.current = of;
  return (
    <Dialog open={of !== null} onOpenChange={(open) => (open ? undefined : closeVideos())}>
      {last.current ? <Videos key={last.current.opening} download={last.current.download} name={last.current.name} off={of === null} /> : null}
    </Dialog>
  );
}

/** Stays while the window fades out, but asks for nothing then (`off`). */
function Videos({ download, name, off }: { download: DownloadRef; name: string; off: boolean }) {
  const t = useT().player.list;
  // By its torrent from the first answer on: a pack that comes through while this is open leaves the engine, and its number with it.
  const hash = useRef<string | null>(null);
  const asked: DownloadRef = hash.current === null ? download : { kind: "hash", id: hash.current };
  const { list, failure } = useEpisodes(asked, { ms: ASK_EVERY_MS, off });
  const kept = useRef(list);
  if (list !== null) {
    kept.current = list;
    hash.current = list.infoHash;
  }
  const shown = list ?? kept.current;
  const own = shown?.episodes.filter((e) => !e.extra) ?? [];
  const extras = shown?.episodes.filter((e) => e.extra) ?? [];
  const ready = shown?.episodes.filter((e) => e.state === "ready").length ?? 0;

  return (
    <DialogContent title={<span className="line-clamp-2 break-words">{name}</span>} description={shown === null ? (failure === null ? t.looking : t.failed) : t.ready(ready, shown.episodes.length)}>
      <DialogBody className="pr-[14px] [scrollbar-gutter:stable]">
        {shown === null ? (
          <p className="flex h-12 items-center gap-2 text-[13px] text-muted-foreground">{failure === null ? <VantaLoader size={16} /> : failure}</p>
        ) : (
          <>
            <Rows label={t.label} episodes={own} download={asked} />
            {extras.length === 0 ? null : (
              <>
                <h3 className="mt-5 mb-2 text-[12px] font-medium text-muted-foreground">{t.extras}</h3>
                <Rows label={t.extras} episodes={extras} download={asked} />
              </>
            )}
          </>
        )}
      </DialogBody>
    </DialogContent>
  );
}

function Rows({ label, episodes, download }: { label: string; episodes: readonly Episode[]; download: DownloadRef }) {
  return (
    <ul aria-label={label} className="divide-y divide-hairline overflow-hidden rounded-xl border border-hairline bg-canvas">
      {episodes.map((episode) => (
        <Row key={episode.id} episode={episode} download={download} />
      ))}
    </ul>
  );
}

const ICONS = { ready: Film, arriving: ArrowDownToLine, checking: ShieldCheck, missing: CircleAlert } as const;

/** Every column has its own width: a row that turns from "downloading" to "watch" moves nothing. */
function Row({ episode, download }: { episode: Episode; download: DownloadRef }) {
  const t = useT().player.list;
  const Icon = episode.playing ? MonitorPlay : episode.state === "ready" && episode.watched ? Check : ICONS[episode.state];
  const place = placeOf(episode);
  const said = episode.playing ? t.open : episode.state !== "ready" ? t.state[episode.state] : episode.watched && place === null ? t.watched : null;
  return (
    <li className="flex h-12 items-center gap-3 pr-2 pl-4 text-[13px]">
      <Icon className={cn("size-4 shrink-0", episode.playing ? "text-brand" : episode.state === "missing" ? "text-warning" : "text-muted-foreground")} aria-hidden />
      <span className={cn("min-w-0 flex-1 truncate", episode.state === "ready" ? "text-foreground" : "text-muted-foreground")} title={episode.file}>
        {episode.title}
      </span>
      <span className={cn("w-[132px] shrink-0 truncate text-right text-[12px] text-muted-foreground", said === null && "numeric")}>{said ?? place ?? formatSize(episode.bytes)}</span>
      <WatchButton className="shrink-0" download={download} id={episode.id} goesOn={goesOn(episode)} disabled={episode.state !== "ready"} />
    </li>
  );
}
