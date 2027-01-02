import { CircleAlert, MonitorPlay, RefreshCw, RotateCcw, SearchX } from "lucide-react";
import { Suspense, useDeferredValue, useEffect, useMemo } from "react";
import { useUiStore } from "@/app/ui-store";
import { openWatchCatalog, refreshWatchCatalog, useWatchCatalog } from "@/app/watch-catalog";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PageHeader } from "@/components/ui/page-header";
import { SearchField } from "@/components/ui/search-field";
import { Select } from "@/components/ui/select";
import { TabStrip } from "@/components/ui/tab-strip";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { ofTab, TABS } from "@/lib/media-tabs";
import type { WatchEntry } from "@/lib/tauri";
import { EntryGrid, Shelf } from "./EntryPosters";
import { FirstReading, RefreshFailed } from "./SourceStates";
import { EntryDetailView } from "./views";
import { useWatchCatalogPage } from "./watch-catalog-page";
import { ANY, decadesOf, genresOf, narrowed, pick, shelvesOf, SORTS, stillThere, type WatchSort } from "./watch-catalog-view";

/** İzleme Kataloğu: films, series and anime to choose from; what is here already is the page above it in the menu. */
export function WatchCatalogPage() {
  useEffect(openWatchCatalog, []);
  const detailId = useUiStore((s) => s.detailEntryId);
  return detailId === null ? (
    <CatalogList />
  ) : (
    <Suspense fallback={null}>
      <EntryDetailView id={detailId} />
    </Suspense>
  );
}

const NONE: readonly WatchEntry[] = [];

function CatalogList() {
  const t = useT();
  const w = t.watchCatalog;
  const listed = useWatchCatalog((s) => s.entries);
  const source = useWatchCatalog((s) => s.source);
  const failure = useWatchCatalog((s) => s.failure);
  const refreshing = useWatchCatalog((s) => s.refreshing);
  const entries = listed ?? NONE;
  const tab = useWatchCatalogPage((s) => s.tab);
  const query = useWatchCatalogPage((s) => s.query);
  const asked = useWatchCatalogPage((s) => s.narrow[s.tab] ?? ANY);
  const askedOfAll = useWatchCatalogPage((s) => s.narrow.all ?? ANY);
  const sort = useWatchCatalogPage((s) => s.sort);
  const { setTab, setQuery, setNarrow, setSort, clear } = useWatchCatalogPage.getState();
  // Typing stays responsive; the posters catch up a frame later.
  const typed = useDeferredValue(query);

  const all = useMemo(() => ofTab(entries, tab), [entries, tab]);
  const genres = useMemo(() => genresOf(all), [all]);
  const decades = useMemo(() => decadesOf(all), [all]);
  const narrow = useMemo(() => stillThere(asked, genres, decades), [asked, genres, decades]);
  const found = useMemo(() => pick(all, typed, narrow, sort), [all, typed, narrow, sort]);
  const shelves = useMemo(() => (tab === "all" && !narrowed(typed, narrow) ? shelvesOf(entries, sort) : null), [entries, tab, typed, narrow, sort]);
  /** What Hepsi would show for the same words, when this tab finds nothing. */
  const elsewhere = found.length === 0 && tab !== "all" && typed.trim() !== "" ? pick(entries, typed, askedOfAll, sort).length : 0;

  return (
    <>
      <PageHeader title={t.shell.pages["watch-catalog"]} />
      <TabStrip idPrefix="watch-catalog" label={t.media.tabs.label} tabs={TABS.map((id) => ({ id, label: t.media.tabs[id] }))} value={tab} onChange={setTab} />
      <div role="tabpanel" id="watch-catalog-panel" aria-labelledby={`watch-catalog-tab-${tab}`}>
        <p role="status" className="sr-only">
          {all.length === 0 ? "" : found.length === 0 ? w.noMatch.title : t.media.found(found.length)}
        </p>
        {listed === null || source === null ? (
          // Read from this PC: it is there before anything else could be shown.
          failure === null ? null : (
            <EmptyState icon={CircleAlert} art="errorBlot" className="mt-5" title={w.notices.readFailed} description={failure}>
              <Button className="mt-5" onClick={openWatchCatalog}>
                <RotateCcw aria-hidden />
                {t.common.retry}
              </Button>
            </EmptyState>
          )
        ) : source.connected && !source.ready ? (
          <FirstReading source={source} />
        ) : all.length === 0 ? (
          <EmptyState icon={MonitorPlay} art="media" className="mt-5" title={entries.length === 0 ? w.empty.title : w.noneOf} description={entries.length === 0 ? w.empty.body : w.noneOfBody} />
        ) : (
          <>
            {/* One row at every width and on every tab: only the search gives way. */}
            <div className="mt-5 mb-5 flex items-center gap-2">
              <SearchField
                className="flex-1"
                label={w.searchIn}
                value={query}
                onChange={setQuery}
                aside={
                  <Rich
                    text={t.media.count}
                    values={{
                      count: (
                        <span className="tabular-nums text-muted-foreground">
                          {found.length === all.length ? "" : `${formatCount(found.length)} / `}
                          {formatCount(all.length)}
                        </span>
                      ),
                    }}
                  />
                }
              />
              <Select
                aria-label={w.genre}
                className="w-[132px] shrink-0"
                narrows={narrow.genre !== null}
                value={narrow.genre ?? ""}
                onValueChange={(v) => setNarrow({ genre: v === "" ? null : v })}
                options={[{ value: "", label: w.anyGenre }, ...genres.map((g) => ({ value: g, label: g }))]}
              />
              <Select
                aria-label={w.year}
                className="w-[112px] shrink-0"
                narrows={narrow.decade !== null}
                value={narrow.decade === null ? "" : String(narrow.decade)}
                onValueChange={(v) => setNarrow({ decade: v === "" ? null : Number(v) })}
                options={[{ value: "", label: w.anyYear }, ...decades.map((d) => ({ value: String(d), label: w.decade(d) }))]}
              />
              <Select aria-label={t.media.sorting} className="w-[132px] shrink-0" value={sort} onValueChange={(v) => setSort(v as WatchSort)} options={SORTS.map((s) => ({ value: s, label: w.sorts[s] }))} />
              {/* The loader takes the arrow's place in the same 16 px; nothing moves. */}
              {source.connected ? (
                <Button disabled={refreshing} aria-label={w.refresh} title={w.refresh} onClick={() => void refreshWatchCatalog()} className="shrink-0 disabled:opacity-100">
                  {refreshing ? <VantaLoader size={16} /> : <RefreshCw aria-hidden />}
                  <span className="hidden @4xl:inline">{w.refresh}</span>
                </Button>
              ) : null}
            </div>
            <RefreshFailed source={source} />
            {shelves !== null ? (
              <div className="flex flex-col gap-5">
                {shelves.map((shelf) => (
                  <Shelf key={shelf.tab} tab={shelf.tab} entries={shelf.entries} onAll={setTab} />
                ))}
              </div>
            ) : found.length > 0 ? (
              <EntryGrid entries={found} />
            ) : (
              <EmptyState icon={SearchX} title={w.noMatch.title} description={typed.trim() === "" ? w.noMatch.filters : (narrowed("", narrow) ? w.noMatch.both : t.media.noMatch.search)(typed.trim())}>
                <div className="mt-5 flex gap-2">
                  {elsewhere > 0 ? <Button onClick={() => setTab("all")}>{t.media.noMatch.elsewhere(elsewhere)}</Button> : null}
                  <Button onClick={clear}>{t.media.noMatch.clear}</Button>
                </div>
              </EmptyState>
            )}
          </>
        )}
      </div>
    </>
  );
}
