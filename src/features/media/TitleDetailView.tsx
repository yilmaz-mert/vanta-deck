import { ArrowLeft, Check, Clapperboard, Ellipsis, FolderOpen, ListX, Pencil, Play, RotateCcw, RotateCw } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { leaveOut, markWatched, revealFile, useMinute, useTitle, watchTitle } from "@/app/media";
import { usePlayer, useWatching } from "@/app/player";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { ColophonGroup, ColophonLine } from "@/components/ui/colophon";
import { EmptyState } from "@/components/ui/empty-state";
import { Menu, MenuItem, MenuSeparator } from "@/components/ui/menu";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { type Messages, useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import { flyToGrid } from "@/lib/cover-flight";
import { formatEta, formatSize } from "@/lib/format";
import type { TitlePage, Version } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { AskPanel } from "./AskPanel";
import { EpisodeList, type Placing } from "./EpisodeList";
import { anySeen, endsAt, filesOf, firstSeason, isSeen, seasonLine, seasonTitle, standLine, watchLabel, whyLine } from "./media-view";
import { backFrom } from "./MediaGrid";
import { SeasonStrip } from "./SeasonStrip";
import { FileButtons, VersionList } from "./Versions";

const FixDialog = lazy(() => import("./FixDialog").then((m) => ({ default: m.FixDialog })));
const PlaceDialog = lazy(() => import("./PlaceDialog").then((m) => ({ default: m.PlaceDialog })));

export function TitleDetailView({ id }: { id: string }) {
  const t = useT();
  const m = t.media;
  const p = m.page;
  const { page, gone, failure, again } = useTitle(id);
  const closeTitle = useUiStore((s) => s.closeTitle);
  const now = useMinute();
  const [placing, setPlacing] = useState<Placing | null>(null);

  if (page === null) {
    return failure !== null ? (
      <EmptyState icon={Clapperboard} art="errorBlot" title={p.failed} description={failure}>
        <div className="mt-5 flex gap-2">
          <Button onClick={again}>
            <RotateCw />
            {t.common.retry}
          </Button>
          <Button onClick={closeTitle}>
            <ArrowLeft />
            {p.back}
          </Button>
        </div>
      </EmptyState>
    ) : gone ? (
      <EmptyState icon={Clapperboard} art="errorBlot" title={p.notFound} description={p.notFoundBody}>
        <Button className="mt-5" onClick={closeTitle}>
          <ArrowLeft />
          {p.back}
        </Button>
      </EmptyState>
    ) : null;
  }
  const { card } = page;
  return (
    <div>
      <button
        type="button"
        data-part="back"
        onClick={() => {
          flyToGrid(card.id);
          backFrom(card.id);
          closeTitle();
        }}
        className="-ml-2 mb-4 inline-flex h-8 items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-elevated hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ArrowLeft className="size-4" aria-hidden />
        {p.back}
      </button>

      {/* `data-cover-slot`: where a cover flight lands (`cover-flight.ts`); `data-part`: what opens after it. */}
      <div data-cover-slot={card.id} className="flex items-start gap-7">
        <div className="w-[152px] shrink-0 @4xl:w-[184px]">
          <GameCover game={{ id: card.id, title: card.name, coverPath: card.coverPath }} eager className="w-full rounded-[12px] border border-hairline-strong shadow-lift" />
        </div>
        <div data-part="title" className="min-w-0 flex-1 pt-1">
          <Head key={card.id} page={page} now={now} />
        </div>
      </div>

      <div data-part="body" className="mt-8 flex flex-col gap-3">
        <AskPanel page={page} />
        {page.seasons.length > 0 ? <Seasons key={card.id} page={page} now={now} onPlace={setPlacing} /> : null}
        {/* One file is not a choice of versions. */}
        {page.versions.length > 0 ? (
          <Panel>
            <PanelHeader title={page.versions.length > 1 ? m.version.title : m.colophon.files} />
            <VersionList versions={page.versions} label={card.name} chosen={card.upNext?.fileId ?? null} onPlace={(file) => setPlacing({ file, season: null, episode: null, extra: false })} className="px-5 pb-1" />
          </Panel>
        ) : null}
        <Files page={page} onPlace={setPlacing} />
        <Colophon page={page} />
      </div>
      <Suspense fallback={null}>{placing ? <PlaceDialog {...placing} title={card} onClose={() => setPlacing(null)} /> : null}</Suspense>
    </div>
  );
}

function aboutLine({ card, status, seasons }: TitlePage, m: Messages): string {
  const p = m.media.page;
  const kind = card.anime ? (card.kind === "film" ? p.kind.animeFilm : p.kind.anime) : p.kind[card.kind];
  const numbered = seasons.filter((s) => s.number !== null && s.number > 0);
  const length = numbered.length > 1 ? p.seasons(numbered.length) : seasons.length > 0 ? p.episodes(seasons.reduce((n, s) => n + s.episodes.length, 0)) : card.seconds === null ? null : formatEta(card.seconds);
  return [card.year, kind, length, status === null || card.kind === "film" ? null : p.status[status]].filter((x) => x !== null).join(" · ");
}

function Head({ page, now }: { page: TitlePage; now: number }) {
  const m = useT();
  const p = m.media.page;
  const { card } = page;
  const [fixing, setFixing] = useState(false);
  const canWatch = useWatching();
  // Opened with the keyboard, the page is read from its name on.
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus({ preventScroll: true }), []);
  const next = card.upNext?.fileId ?? null;
  const busy = useSteady(usePlayer((s) => next !== null && (s.opening?.id === next || s.state?.preparing === next)));
  // When it would be over counts only for who could start now.
  const stand = standLine(page, m);
  const facts = next === null || card.left === null ? null : [card.goesOn ? m.media.left(formatEta(card.left)) : formatEta(card.left), m.media.ends(endsAt(now, card.left))].join(" · ");
  const why = whyLine(page, m);
  const reveal = (
    <Button disabled={next === null} variant={canWatch === false ? "primary" : "secondary"} className={canWatch === false ? "h-10 px-5" : "h-10"} onClick={() => next !== null && void revealFile(next)}>
      <FolderOpen />
      {p.reveal}
    </Button>
  );
  return (
    <>
      <h1 ref={heading} tabIndex={-1} className="text-[28px] leading-[1.1] font-semibold tracking-[-0.03em] text-balance text-foreground outline-none">{card.name}</h1>
      <p className="mt-2 text-[13px] tabular-nums text-muted-foreground">
        <Dotted text={aboutLine(page, m)} />
      </p>
      <div className="mt-5 flex flex-wrap items-center gap-2">
        {canWatch !== false ? (
          <Button variant={isSeen(card) ? "secondary" : "primary"} className="h-10 px-5" disabled={next === null || canWatch === null} aria-busy={busy || undefined} onClick={() => watchTitle(card)}>
            {busy ? <VantaLoader size={16} tone="mono" /> : <Play className="fill-current stroke-current" aria-hidden />}
            {watchLabel(card, m)}
          </Button>
        ) : null}
        {reveal}
        <Menu
          trigger={
            <Button size="icon" className="size-10" aria-label={p.moreActions} title={p.moreActions}>
              <Ellipsis />
            </Button>
          }
        >
          {isSeen(card) || filesOf(page).length === 0 ? null : (
            <MenuItem icon={Check} onSelect={() => void markWatched(filesOf(page), true)}>
              {p.markSeen}
            </MenuItem>
          )}
          {anySeen(page) ? (
            <MenuItem icon={RotateCcw} onSelect={() => void markWatched(filesOf(page), false)}>
              {p.markUnseen}
            </MenuItem>
          ) : null}
          <MenuItem icon={Pencil} onSelect={() => setFixing(true)}>
            {p.fix}
          </MenuItem>
          {card.onDisk ? (
            <>
              <MenuSeparator />
              <MenuItem icon={ListX} hint={m.media.notices.filesStay} onSelect={() => void leaveOut(card)}>
                {p.leaveOut}
              </MenuItem>
            </>
          ) : null}
        </Menu>
      </div>
      <Suspense fallback={null}>{fixing ? <FixDialog card={card} onClose={() => setFixing(false)} /> : null}</Suspense>
      {facts === null && why === null ? null : (
        <p className="mt-3 text-[13px] tabular-nums text-foreground">
          {facts === null ? null : <Dotted text={facts} />}
          {why === null ? null : (
            <span className={cn("text-[12px] text-faint", facts !== null && "ml-3")}>{why}</span>
          )}
        </p>
      )}
      {stand === null ? null : <p className={cn("text-[13px] tabular-nums text-muted-foreground", facts === null && why === null ? "mt-3" : "mt-1.5")}>{stand}</p>}
      {page.summary === null ? null : <Summary text={page.summary} />}
    </>
  );
}

function Summary({ text }: { text: string }) {
  const p = useT().media.page;
  const [all, setAll] = useState(false);
  const long = text.length > 280;
  return (
    <div className="mt-5 max-w-[74ch]">
      <p className={cn("text-[13px] leading-relaxed text-pretty text-muted-foreground select-text", long && !all && "line-clamp-3")}>{text}</p>
      {long ? (
        <button type="button" aria-expanded={all} onClick={() => setAll(!all)} className="mt-1 rounded text-[12px] font-medium text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring">
          {all ? p.less : p.more}
        </button>
      ) : null}
    </div>
  );
}

function Seasons({ page, now, onPlace }: { page: TitlePage; now: number; onPlace: (placing: Placing) => void }) {
  const m = useT();
  // By its number: a season may come or go while the page is open.
  const [picked, setPicked] = useState<{ season: number | null } | null>(null);
  const found = picked === null ? -1 : page.seasons.findIndex((s) => s.number === picked.season);
  const at = found >= 0 ? found : firstSeason(page);
  const season = page.seasons[at];
  if (season === undefined) return null;
  const next = page.card.upNext?.fileId ?? null;
  return (
    <Panel aria-label={seasonTitle(season, m)}>
      <header className="flex min-h-14 items-center gap-4 px-5 pt-3 pb-1">
        {page.seasons.length > 1 ? (
          <Select aria-label={m.media.season.pick} className="w-auto min-w-[136px]" value={String(at)} onValueChange={(v) => setPicked({ season: page.seasons[Number(v)]?.number ?? null })} options={page.seasons.map((s, i) => ({ value: String(i), label: seasonTitle(s, m) }))} />
        ) : (
          <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{seasonTitle(season, m)}</h2>
        )}
        <p className="ml-auto text-[12px] tabular-nums text-muted-foreground">
          <Dotted text={seasonLine(season, m)} />
        </p>
      </header>
      <SeasonStrip season={season} next={next} now={now} />
      <EpisodeList key={season.number ?? "counted"} page={page} season={season} next={next} now={now} onPlace={onPlace} />
    </Panel>
  );
}

/** Files without a place, and what lies beside the episodes. */
function Files({ page, onPlace }: { page: TitlePage; onPlace: (placing: Placing) => void }) {
  const m = useT().media;
  const rows = (files: readonly Version[], place: boolean) => (
    <ul className="divide-y divide-hairline border-t border-hairline">
      {files.map((file) => (
        <li key={file.fileId} className="flex h-12 items-center gap-3 pr-4 pl-5 text-[13px]">
          <span className="min-w-0 flex-1 truncate text-foreground" title={file.fileName}>
            {file.fileName}
          </span>
          <span className="numeric shrink-0 text-[12px] text-faint">{formatSize(file.bytes)}</span>
          {place ? (
            <FileButtons version={file} label={file.fileName}>
              <Button size="sm" onClick={() => onPlace({ file, season: page.seasons.length === 1 ? (page.seasons[0]?.number ?? null) : null, episode: null, extra: false })}>
                {m.unplaced.place}
              </Button>
            </FileButtons>
          ) : (
            <FileButtons version={file} label={file.fileName} onPlace={() => onPlace({ file, season: null, episode: null, extra: true })} />
          )}
        </li>
      ))}
    </ul>
  );
  return (
    <>
      {page.unplaced.length === 0 ? null : (
        <Panel>
          <PanelHeader title={m.unplaced.title} />
          <p className="px-5 pb-3 text-[12px] text-muted-foreground">{m.unplaced.hint}</p>
          {rows(page.unplaced, true)}
        </Panel>
      )}
      {page.extras.length === 0 ? null : (
        <Panel>
          <PanelHeader title={m.extras} className="pb-3" />
          {rows(page.extras, false)}
        </Panel>
      )}
    </>
  );
}

function Colophon({ page }: { page: TitlePage }) {
  const m = useT().media;
  const c = m.colophon;
  const files = [...page.versions, ...page.seasons.flatMap((s) => s.episodes.flatMap((e) => e.versions)), ...page.unplaced, ...page.extras].filter((v) => v.state !== "gone");
  return (
    <Panel className="pb-2">
      <PanelHeader title={c.title} />
      <ColophonGroup>
        {page.originalName === null ? null : <ColophonLine term={c.originalName}>{page.originalName}</ColophonLine>}
        {page.country === null ? null : <ColophonLine term={c.country}>{page.country}</ColophonLine>}
        <ColophonLine term={c.files}>
          <span className="numeric">{files.length}</span>
        </ColophonLine>
        <ColophonLine term={c.size}>
          <span className="numeric">{formatSize(files.reduce((n, v) => n + v.bytes, 0))}</span>
        </ColophonLine>
        {page.source === null ? null : <ColophonLine term={c.source}>{page.source}</ColophonLine>}
      </ColophonGroup>
    </Panel>
  );
}
