import { Check, Play } from "lucide-react";
import { memo } from "react";
import { watchTitle } from "@/app/media";
import { useCanWatch } from "@/app/player";
import { useUiStore } from "@/app/ui-store";
import { PosterCard, PosterGrid } from "@/components/game/PosterGrid";
import { TitlePlate } from "@/components/game/TitlePlate";
import { ProgressBar } from "@/components/ui/progress-bar";
import { useT } from "@/i18n";
import type { TitleCard } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { cardLine, isSeen, shareOf } from "./media-view";

/** The library's grid, with films. `now`: a time was picked, so each says when it would end. */
export const MediaGrid = memo(function MediaGrid({ titles, now }: { titles: readonly TitleCard[]; now: number | null }) {
  const t = useT().media;
  return (
    <PosterGrid items={titles} label={t.list}>
      {(title, at) => <MediaCard key={title.id} title={title} now={now} at={at} of={titles.length} />}
    </PosterGrid>
  );
});

/** Begun: how far, along the poster's foot. Seen: a small tick in its corner. Nothing else lies on a poster. */
function Mark({ title }: { title: TitleCard }) {
  const m = useT().media;
  if (title.goesOn) {
    return (
      <span className="absolute inset-x-0 bottom-0 bg-scrim/60 px-2 pt-2 pb-1.5">
        <ProgressBar value={shareOf(title)} label={m.goOn.label(title.name)} state="neutral" size="sm" />
      </span>
    );
  }
  if (!isSeen(title)) return null;
  return (
    <span aria-hidden className="absolute top-2 right-2 grid size-6 place-items-center rounded-full border border-hairline bg-canvas/85 text-foreground">
      <Check className="size-3.5" strokeWidth={2.25} />
    </span>
  );
}

function MediaCard({ title, now, at, of }: { title: TitleCard; now: number | null; at: number; of: number }) {
  const m = useT();
  const c = m.media.card;
  const openTitle = useUiStore((s) => s.openTitle);
  const canWatch = useCanWatch();
  return (
    <PosterCard
      id={title.id}
      name={title.name}
      coverPath={title.coverPath}
      line={cardLine(title, now, m)}
      strong={title.ask !== null}
      openLabel={c.open(title.name)}
      onOpen={openTitle}
      at={at}
      of={of}
      plate={<TitlePlate id={title.id} kind={title.kind} />}
      mark={<Mark title={title} />}
    >
      {canWatch && title.upNext !== null ? (
        <button
          type="button"
          onClick={() => watchTitle(title)}
          aria-label={title.goesOn ? c.goOn(title.name) : c.watch(title.name)}
          className={cn(
            "absolute bottom-2.5 left-2.5 inline-flex h-8 items-center gap-1.5 rounded-lg bg-brand-strong px-3 text-[12px] font-medium text-primary-foreground outline-none",
            "opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
            "hover:bg-brand-strong-hover",
          )}
        >
          <Play className="size-3.5" fill="currentColor" aria-hidden />
          {title.goesOn ? m.player.goOn : m.player.watch}
        </button>
      ) : null}
    </PosterCard>
  );
}
