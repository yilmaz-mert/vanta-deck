import { ArrowRight, Download, ListVideo } from "lucide-react";
import { memo, useEffect } from "react";
import { useUiStore } from "@/app/ui-store";
import { downloadEntry, wantCover } from "@/app/watch-catalog";
import { GameCover } from "@/components/game/GameCover";
import { PosterGrid, PosterRow } from "@/components/game/PosterGrid";
import { TitlePlate } from "@/components/game/TitlePlate";
import { Button } from "@/components/ui/button";
import { formatCount, useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import { flyToPage } from "@/lib/cover-flight";
import type { WatchEntry } from "@/lib/tauri";
import { cardLine, type ShelfTab } from "./watch-catalog-view";

/** Under a cover: two lines of a name, one of facts and the button. */
const BODY_HEIGHT = 122;

export const EntryGrid = memo(function EntryGrid({ entries }: { entries: readonly WatchEntry[] }) {
  const w = useT().watchCatalog;
  return (
    <PosterGrid items={entries} label={w.list} bodyHeight={BODY_HEIGHT}>
      {(entry, at) => <EntryCard key={entry.id} entry={entry} at={at} of={entries.length} />}
    </PosterGrid>
  );
});

/** One kind on Hepsi: a row of it, and the way to its tab. */
export const Shelf = memo(function Shelf({ tab, entries, onAll }: { tab: ShelfTab; entries: readonly WatchEntry[]; onAll: (tab: ShelfTab) => void }) {
  const m = useT();
  const title = m.media.tabs[tab];
  return (
    <section aria-label={title}>
      <header className="mb-2.5 flex h-8 items-center gap-2.5">
        <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{title}</h2>
        <span className="text-[12px] text-faint tabular-nums">{formatCount(entries.length)}</span>
        <Button size="sm" variant="ghost" className="-mr-2 ml-auto" aria-label={m.watchCatalog.allOf(title)} onClick={() => onAll(tab)}>
          {m.watchCatalog.all}
          <ArrowRight aria-hidden />
        </Button>
      </header>
      <PosterRow items={entries} label={title} bodyHeight={BODY_HEIGHT}>
        {(entry, at) => <EntryCard key={entry.id} entry={entry} at={at} of={entries.length} />}
      </PosterRow>
    </section>
  );
});

/** A card as the game catalog has it: the cover opens the entry's page, the button the download window. */
const EntryCard = memo(function EntryCard({ entry, at, of }: { entry: WatchEntry; at: number; of: number }) {
  const m = useT();
  const w = m.watchCatalog;
  const openEntry = useUiStore((s) => s.openEntry);
  const { id, name, coverWaits } = entry;
  const line = cardLine(entry, m);
  useEffect(() => (coverWaits ? wantCover(id) : undefined), [id, coverWaits]);
  return (
    <article role="listitem" aria-posinset={at} aria-setsize={of} className="poster-card flex h-full min-w-0 flex-col rounded-[10px]">
      <button
        type="button"
        data-cover-id={id}
        onClick={(e) => {
          flyToPage(id, e.currentTarget);
          openEntry(id);
        }}
        aria-label={m.media.card.open(name)}
        className="block w-full overflow-hidden rounded-t-[9px] outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <GameCover game={{ id, title: name, coverPath: entry.coverPath }} plate={<TitlePlate id={id} kind={entry.kind} />} />
      </button>
      <div className="flex min-h-0 min-w-0 flex-1 flex-col px-3 pt-2.5 pb-3">
        <h3 className="line-clamp-2 text-[13px] leading-snug font-medium text-pretty text-foreground" title={name}>
          {name}
        </h3>
        <p className="mt-0.5 truncate text-[12px] text-faint tabular-nums" title={line}>
          <Dotted text={line} />
        </p>
        <div className="mt-auto">
          {entry.offer === "one" ? (
            <Button size="sm" variant="secondary" className="w-full" aria-label={w.downloadOf(name)} onClick={() => downloadEntry(id)}>
              <Download aria-hidden />
              {w.download}
            </Button>
          ) : entry.offer === "parts" ? (
            <Button size="sm" variant="secondary" className="w-full" aria-label={w.chooseOf(name)} onClick={() => openEntry(id)}>
              <ListVideo aria-hidden />
              {w.choose}
            </Button>
          ) : (
            // Not a faded button: there is nothing to press. As tall as one, so that the cards agree.
            <p className="flex h-8 items-center text-[12px] text-faint">{w.noLink}</p>
          )}
        </div>
      </div>
    </article>
  );
});
