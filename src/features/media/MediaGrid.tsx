import { Play } from "lucide-react";
import { memo } from "react";
import { watchTitle } from "@/app/media";
import { useCanWatch } from "@/app/player";
import { useUiStore } from "@/app/ui-store";
import { PosterCard, PosterGrid } from "@/components/game/PosterGrid";
import { useT } from "@/i18n";
import type { TitleCard } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { cardLine } from "./media-view";

/** The library's grid, with films. `now`: a time was picked, so each says when it would end. */
export const MediaGrid = memo(function MediaGrid({ titles, now }: { titles: readonly TitleCard[]; now: number | null }) {
  const t = useT().media;
  return (
    <PosterGrid items={titles} label={t.list}>
      {(title, at) => <MediaCard key={title.id} title={title} now={now} at={at} of={titles.length} />}
    </PosterGrid>
  );
});

function MediaCard({ title, now, at, of }: { title: TitleCard; now: number | null; at: number; of: number }) {
  const m = useT();
  const c = m.media.card;
  const openTitle = useUiStore((s) => s.openTitle);
  const canWatch = useCanWatch();
  return (
    <PosterCard id={title.id} name={title.name} coverPath={title.coverPath} line={cardLine(title, now, m)} strong={title.ask !== null} openLabel={c.open(title.name)} onOpen={openTitle} at={at} of={of}>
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
