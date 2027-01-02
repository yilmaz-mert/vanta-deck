import { CircleAlert, MonitorPlay, RefreshCw, RotateCcw, SearchX } from "lucide-react";
import { Suspense, useDeferredValue, useEffect, useMemo } from "react";
import { useMinute } from "@/app/media";
import { useUiStore } from "@/app/ui-store";
import { openWatchCatalog, refreshWatchCatalog, useWatchCatalog } from "@/app/watch-catalog";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PageHeader } from "@/components/ui/page-header";
import { SearchField } from "@/components/ui/search-field";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { TabStrip } from "@/components/ui/tab-strip";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { ofTab, TABS } from "@/lib/media-tabs";
import type { WatchEntry } from "@/lib/tauri";
import { EntryGrid, Shelf } from "./EntryPosters";
import { EntryList } from "./EntryList";
import { FilterPopover } from "./FilterPopover";
import { FirstReading, RefreshFailed } from "./SourceStates";
import { EntryDetailView } from "./views";
import { useWatchCatalogPage } from "./watch-catalog-page";
import { ANY, decadesOf, genresOf, kindsOf, narrowed, pick, rowsOf, shelvesOf, sortOr, sortsOf, stillThere, type WatchSort, type WatchView } from "./watch-catalog-view";

/** İzleme Kataloğu: films, series and anime to choose from; what is here already is the page above it in the menu. */
export function WatchCatalogPage() {
  useEffect(openWatchCatalog, []);
  useEffect(() => useWatchCatalogPage.getState().visit(Math.floor(Date.now() / 1000)), []);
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
  const kinds = useMemo(() => kindsOf(entries), [entries]);
  // With one kind alone there are no tabs, and so no tab to be on.
  const manyKinds = kinds.length > 1;
  const chosenTab = useWatchCatalogPage((s) => s.tab);
  const tab = manyKinds ? chosenTab : "all";
  const query = useWatchCatalogPage((s) => s.query);
  const asked = useWatchCatalogPage((s) => s.narrow[manyKinds ? s.tab : "all"] ?? ANY);
  const askedOfAll = useWatchCatalogPage((s) => s.narrow.all ?? ANY);
  const chosenSort = useWatchCatalogPage((s) => s.sort);
  const view: WatchView = useWatchCatalogPage((s) => s.views[manyKinds ? s.tab : "all"] ?? "list");
  const since = useWatchCatalogPage((s) => s.since);
  const { setTab, setQuery, setNarrow, setSort, setView, clear } = useWatchCatalogPage.getState();
  const now = useMinute();
  // Typing stays responsive; the list catches up a frame later.
  const typed = useDeferredValue(query);

  const all = useMemo(() => ofTab(entries, tab), [entries, tab]);
  const sorts = useMemo(() => sortsOf(all), [all]);
  const sort = sortOr(chosenSort, sorts);
  const genres = useMemo(() => genresOf(all), [all]);
  const decades = useMemo(() => decadesOf(all), [all]);
  const narrow = useMemo(() => stillThere(asked, genres, decades), [asked, genres, decades]);
  const found = useMemo(() => pick(all, typed, narrow, sort, since), [all, typed, narrow, sort, since]);
  // The day changes the headings: it is read again each minute.
  const rows = useMemo(() => rowsOf(found, sort, now), [found, sort, now]);
  const shelves = useMemo(() => (view === "grid" && manyKinds && tab === "all" && !narrowed(typed, narrow) ? shelvesOf(entries, sort) : null), [view, manyKinds, entries, tab, typed, narrow, sort]);
  /** What Hepsi would show for the same words, when this tab finds nothing. */
  const elsewhere = found.length === 0 && tab !== "all" && typed.trim() !== "" ? pick(entries, typed, askedOfAll, sort, since).length : 0;
  const onlyKind = kinds.length === 1 && kinds[0] !== undefined ? t.media.tabs[kinds[0]] : null;

  return (
    <>
      <PageHeader title={t.shell.pages["watch-catalog"]} />
      {manyKinds ? (
        <TabStrip idPrefix="watch-catalog" label={t.media.tabs.label} tabs={TABS.map((id) => ({ id, label: t.media.tabs[id] }))} value={tab} onChange={setTab} />
      ) : onlyKind !== null ? (
        // In place of a strip of one tab: what the catalog holds, and how many.
        <p className="mt-1 text-[13px] text-muted-foreground tabular-nums">{w.only(onlyKind, formatCount(entries.length))}</p>
      ) : null}
      <div role={manyKinds ? "tabpanel" : undefined} id={manyKinds ? "watch-catalog-panel" : undefined} aria-labelledby={manyKinds ? `watch-catalog-tab-${tab}` : undefined}>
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
            <div className="mt-5 mb-3 flex items-center gap-2">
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
              <Select aria-label={t.media.sorting} className="w-[150px] shrink-0 @4xl:w-[176px]" value={sort} onValueChange={(v) => setSort(v as WatchSort)} options={sorts.map((s) => ({ value: s, label: w.sorts[s] }))} />
              <FilterPopover narrow={narrow} genres={genres} decades={decades} onChange={setNarrow} onClear={clear} />
              <Segmented label={w.views.label} options={{ list: w.views.list, grid: w.views.grid }} value={view} onChange={setView} />
              {/* The loader takes the arrow's place in the same 16 px; nothing moves. */}
              {source.connected ? (
                <Button disabled={refreshing} aria-label={w.refresh} title={w.refresh} onClick={() => void refreshWatchCatalog()} className="shrink-0 disabled:opacity-100">
                  {refreshing ? <VantaLoader size={16} /> : <RefreshCw aria-hidden />}
                </Button>
              ) : null}
            </div>
            <RefreshFailed source={source} />
            {shelves !== null ? (
              <div className="mt-2 flex flex-col gap-5">
                {shelves.map((shelf) => (
                  <Shelf key={shelf.tab} tab={shelf.tab} entries={shelf.entries} onAll={setTab} />
                ))}
              </div>
            ) : found.length > 0 ? (
              view === "list" ? (
                <EntryList rows={rows} count={found.length} since={since} manyKinds={manyKinds && tab === "all"} now={now} />
              ) : (
                <div className="mt-2">
                  <EntryGrid entries={found} />
                </div>
              )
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
