import { ArrowLeft, Download, MonitorPlay } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useUiStore } from "@/app/ui-store";
import { downloadEntry, useWatchCatalog, wantCover } from "@/app/watch-catalog";
import { GameCover } from "@/components/game/GameCover";
import { backFrom } from "@/components/game/PosterGrid";
import { Button } from "@/components/ui/button";
import { ColophonGroup, ColophonLine } from "@/components/ui/colophon";
import { EmptyState } from "@/components/ui/empty-state";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { Summary } from "@/components/ui/summary";
import { useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import { flyToGrid } from "@/lib/cover-flight";
import { formatEta } from "@/lib/format";
import { ipc, type WatchDetail } from "@/lib/tauri";
import { aboutLine, firstSeason, seasonTitle } from "./watch-catalog-view";

/** One entry of the watch catalog, laid out like the page of a title that is here (`TitleDetailView`). */
export function EntryDetailView({ id }: { id: string }) {
  const m = useT();
  const w = m.watchCatalog;
  const entry = useWatchCatalog((s) => s.entries?.find((e) => e.id === id));
  const asking = useWatchCatalog((s) => s.entries === null && s.failure === null);
  const detail = useDetail(id);
  const closeEntry = useUiStore((s) => s.closeEntry);
  // Opened with the keyboard, the page is read from its name on.
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus({ preventScroll: true }), []);

  const coverWaits = entry?.coverWaits === true;
  useEffect(() => (coverWaits ? wantCover(id) : undefined), [id, coverWaits]);

  if (entry === undefined) {
    if (asking) return null;
    return (
      <EmptyState icon={MonitorPlay} art="errorBlot" title={w.notFound} description={w.notFoundBody}>
        <Button className="mt-5" onClick={closeEntry}>
          <ArrowLeft />
          {m.shell.pages["watch-catalog"]}
        </Button>
      </EmptyState>
    );
  }
  return (
    <div>
      <button
        type="button"
        data-part="back"
        onClick={() => {
          flyToGrid(entry.id);
          backFrom(entry.id);
          closeEntry();
        }}
        className="-ml-2 mb-4 inline-flex h-8 items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-elevated hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ArrowLeft className="size-4" aria-hidden />
        {m.shell.pages["watch-catalog"]}
      </button>

      {/* `data-cover-slot`: where a cover flight lands (`cover-flight.ts`); `data-part`: what opens after it. */}
      <div data-cover-slot={entry.id} className="flex items-start gap-7">
        <div className="w-[152px] shrink-0 @4xl:w-[184px]">
          <GameCover game={{ id: entry.id, title: entry.name, coverPath: entry.coverPath }} eager className="w-full rounded-lg border border-hairline-strong shadow-lift" />
        </div>
        <div data-part="title" className="min-w-0 flex-1 pt-1">
          <h1 ref={heading} tabIndex={-1} className="text-[28px] leading-[1.1] font-semibold tracking-[-0.03em] text-balance text-foreground outline-none">
            {entry.name}
          </h1>
          <p className="mt-2 text-[13px] tabular-nums text-muted-foreground">
            <Dotted text={aboutLine(entry, detail?.seasons ?? [], m)} />
          </p>
          {entry.offer === "one" ? (
            <Button variant="primary" className="mt-4" onClick={() => downloadEntry(id)}>
              <Download aria-hidden />
              {w.download}
            </Button>
          ) : null}
          {detail === null || detail.summary === null ? null : <Summary key={entry.id} text={detail.summary} />}
        </div>
      </div>

      <div data-part="body" className="mt-8 flex flex-col gap-3">
        {detail !== null && detail.seasons.length > 0 ? <Seasons key={entry.id} id={entry.id} seasons={detail.seasons} /> : null}
        {entry.originalName === null && entry.genres.length === 0 ? null : (
          <Panel className="pb-2">
            <PanelHeader title={m.media.colophon.title} />
            <ColophonGroup>
              {entry.originalName === null ? null : <ColophonLine term={m.media.colophon.originalName}>{entry.originalName}</ColophonLine>}
              {entry.genres.length === 0 ? null : <ColophonLine term={w.genre}>{entry.genres.join(", ")}</ColophonLine>}
            </ColophonGroup>
          </Panel>
        )}
      </div>
    </div>
  );
}

/** Its summary and seasons; `null` until they are read. Asked again when the catalog changes. */
function useDetail(id: string): WatchDetail | null {
  const revision = useWatchCatalog((s) => s.revision);
  const [read, setRead] = useState<{ id: string; detail: WatchDetail } | null>(null);
  useEffect(() => {
    let gone = false;
    ipc.watchCatalog
      .detail(id)
      .then((detail) => !gone && setRead({ id, detail }))
      // It left the catalog: the page says so itself.
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, [id, revision]);
  return read?.id === id ? read.detail : null;
}

function Seasons({ id, seasons }: { id: string; seasons: WatchDetail["seasons"] }) {
  const m = useT();
  const w = m.watchCatalog;
  const [at, setAt] = useState(() => firstSeason(seasons));
  const season = seasons[at] ?? seasons[0];
  if (season === undefined) return null;
  // One place for it in every row, so the lengths stand under each other.
  const some = season.episodes.some((episode) => episode.hasDownload);
  return (
    <Panel aria-label={seasonTitle(season, m)}>
      <header className="flex min-h-14 items-center gap-4 px-5 pt-2 pb-2">
        {seasons.length > 1 ? (
          <Select aria-label={m.media.season.pick} className="w-auto min-w-[136px]" value={String(at)} onValueChange={(v) => setAt(Number(v))} options={seasons.map((s, i) => ({ value: String(i), label: seasonTitle(s, m) }))} />
        ) : (
          <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{seasonTitle(season, m)}</h2>
        )}
        <p className="ml-auto text-[12px] tabular-nums text-muted-foreground">{m.media.page.episodes(season.episodes.length)}</p>
        {season.hasDownload ? (
          <Button size="sm" onClick={() => downloadEntry(id, season.number)}>
            <Download aria-hidden />
            {w.seasonDownload}
          </Button>
        ) : null}
      </header>
      <ol className="divide-y divide-hairline border-t border-hairline">
        {season.episodes.map((episode) => (
          <li key={episode.number} className="flex h-12 items-center gap-3 px-5 text-[13px]">
            <span className="numeric w-9 shrink-0 text-faint">{episode.number}</span>
            <span className="min-w-0 flex-1 truncate text-foreground" title={episode.name ?? undefined}>
              {episode.name ?? m.media.episode.nameless(episode.number)}
            </span>
            <span className="shrink-0 text-right text-[12px] tabular-nums text-faint">{episode.seconds === null ? "" : formatEta(episode.seconds)}</span>
            {some ? (
              <span className="-mr-2 size-8 shrink-0">
                {episode.hasDownload ? (
                  <Button
                    size="icon"
                    variant="ghost"
                    className="size-8"
                    aria-label={w.downloadOf(episode.name ?? m.media.episode.nameless(episode.number))}
                    title={w.download}
                    onClick={() => downloadEntry(id, season.number, episode.number)}
                  >
                    <Download aria-hidden />
                  </Button>
                ) : null}
              </span>
            ) : null}
          </li>
        ))}
      </ol>
    </Panel>
  );
}
