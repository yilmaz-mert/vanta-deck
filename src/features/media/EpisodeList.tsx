import { AnimatePresence, motion } from "framer-motion";
import { Check, ChevronDown } from "lucide-react";
import { useState } from "react";
import { markWatched } from "@/app/media";
import { Button } from "@/components/ui/button";
import { type Messages, useT } from "@/i18n";
import { formatEta } from "@/lib/format";
import { DUR, EASE_OUT } from "@/lib/motion";
import type { Season, TitleEpisode, TitlePage, Version } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { airText, episodeName, filesUpTo, foldedOf, isAhead, isWatched, mainVersion, stillFolded } from "./media-view";
import { PlayIcon, VersionList, versionState } from "./Versions";

function stateOf(episode: TitleEpisode, version: Version | null, now: number, m: Messages): string {
  const e = m.media.episode;
  if (version !== null) return versionState(version, m) ?? e.here;
  if (isAhead(episode, now)) return airText(episode, now) ?? e.dateUnknown;
  return episode.airDay === null && episode.airAt === null ? e.dateUnknown : e.notHere;
}

export interface Placing {
  file: Version;
  season: number | null;
  episode: number | null;
  extra: boolean;
}

interface Shared {
  page: TitlePage;
  season: Season;
  next: string | null;
  now: number;
  onPlace: (placing: Placing) => void;
}

/** Every column has its own width: what an episode's state says moves nothing. */
export function EpisodeList(shared: Shared) {
  const { season, next } = shared;
  const m = useT().media.episode;
  // As the page was opened: an episode that is over while it is read does not pull the others up.
  const [atFirst, setFolded] = useState(() => foldedOf(season, next));
  const folded = stillFolded(season, atFirst);
  const [first, last] = [season.episodes[0], season.episodes[folded - 1]];
  const numberOf = (e: TitleEpisode | undefined) => e?.numberTo ?? e?.number ?? e?.absolute ?? 0;
  return (
    <ol className="divide-y divide-hairline border-t border-hairline">
      {folded > 0 ? (
        <li className="flex h-12 items-center gap-3 pr-4 pl-5 text-[13px] text-muted-foreground">
          <Check className="size-3.5 shrink-0" aria-hidden />
          <span className="min-w-0 flex-1 truncate tabular-nums">
            {m.span(first?.number ?? first?.absolute ?? 0, numberOf(last))} · {m.watched}
          </span>
          <Button size="sm" variant="ghost" onClick={() => setFolded(0)}>
            {m.show}
          </Button>
        </li>
      ) : null}
      {season.episodes.map((episode, i) => (i < folded ? null : <Row key={`${episode.season}:${episode.number}:${episode.absolute}:${i}`} {...shared} episode={episode} index={i} />))}
    </ol>
  );
}

/** What it is about stays closed until asked: that is how nobody reads an ending by accident. */
function Row({ page, season, next, now, onPlace, episode, index }: Shared & { episode: TitleEpisode; index: number }) {
  const m = useT();
  const [open, setOpen] = useState(false);
  const isNext = next !== null && episode.versions.some((v) => v.fileId === next);
  const name = episodeName(episode, m);
  const version = mainVersion(episode, next);
  const watched = isWatched(episode);
  const opens = episode.summary !== null || episode.versions.length > 0;
  const number = episode.number ?? episode.absolute;
  const secs = version?.duration ?? episode.runtime;
  const named = episode.name !== null || episode.numberTo !== null;
  return (
    <li>
      <div className="flex h-12 items-center gap-3 pr-4 pl-5 text-[13px]">
        <span className={cn("numeric w-9 shrink-0", isNext ? "text-foreground" : "text-faint")}>
          {number ?? ""}
          {episode.numberTo === null ? "" : `–${episode.numberTo}`}
        </span>
        <span className={cn("min-w-0 flex-1 truncate", isNext ? "font-medium text-foreground" : version === null ? "text-faint" : watched ? "text-muted-foreground" : "text-foreground")} title={named ? name : undefined}>
          {name}
        </span>
        <span className="flex w-[140px] shrink-0 items-center justify-end gap-1.5 text-right text-[12px] tabular-nums text-muted-foreground">
          {watched ? <Check className="size-3.5 shrink-0" aria-hidden /> : null}
          <span className="truncate">{stateOf(episode, version, now, m)}</span>
        </span>
        <span className="w-[74px] shrink-0 text-right text-[12px] tabular-nums text-faint">{secs === null ? "" : formatEta(secs)}</span>
        <span className="flex w-[72px] shrink-0 items-center justify-end gap-2">
          {version === null ? null : <PlayIcon version={version} label={name} quiet={!isNext} />}
          {opens ? (
            <Button size="icon" variant="ghost" aria-expanded={open} aria-label={m.media.episode.details(name)} onClick={() => setOpen(!open)}>
              <ChevronDown className={cn("transition-transform duration-200 ease-out motion-reduce:transition-none", open && "rotate-180")} />
            </Button>
          ) : null}
        </span>
      </div>
      <AnimatePresence initial={false}>
        {open ? (
          <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: DUR.fast, ease: EASE_OUT }} className="pr-4 pb-3 pl-[68px]">
            {episode.summary === null ? null : <p className="max-w-[72ch] pb-1 text-[13px] leading-relaxed text-pretty text-muted-foreground select-text">{episode.summary}</p>}
            {episode.versions.length > 0 ? (
              <>
                <VersionList versions={episode.versions} label={name} chosen={version?.fileId ?? null} onPlace={(file) => onPlace({ file, season: episode.season, episode: number, extra: false })} />
                <div className="-ml-3 flex gap-1">
                  <Button size="sm" variant="ghost" onClick={() => void markWatched(episode.versions.map((v) => v.fileId), !watched)}>
                    {watched ? m.media.page.markUnseen : m.media.page.markSeen}
                  </Button>
                  {index > 0 && season.number !== 0 && !watched ? (
                    <Button size="sm" variant="ghost" onClick={() => void markWatched(filesUpTo(page, season, index), true)}>
                      {m.media.page.markUpTo}
                    </Button>
                  ) : null}
                </div>
              </>
            ) : null}
          </motion.div>
        ) : null}
      </AnimatePresence>
    </li>
  );
}
