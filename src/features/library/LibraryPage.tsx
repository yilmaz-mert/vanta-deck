import { CircleDashed, FilePlus2, FolderSearch, Gamepad2, Search, SearchX, Star, Store as StoreIcon } from "lucide-react";
import { lazy, Suspense, useDeferredValue, useMemo, useState } from "react";
import { isStateSort, LIBRARY_SORTS, type LibrarySort, pickAndScan, selectGames, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Select } from "@/components/ui/select";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { effectiveFilter, filterByStore, STORE_NAME, type StoreFilter, storeSources } from "@/lib/stores";
import { GameGrid } from "./GameGrid";
import { useLibraryView } from "./library-view";
import { StoreFindDialog } from "./StoreFindDialog";
import { GameDetailView } from "./views";

const ScanPreviewDialog = lazy(() => import("./ScanPreviewDialog").then((m) => ({ default: m.ScanPreviewDialog })));
const AddGameDialog = lazy(() => import("./AddGameDialog").then((m) => ({ default: m.AddGameDialog })));

export function LibraryPage() {
  const detailId = useUiStore((s) => s.detailGameId);
  const scanPath = useLibrary((s) => s.scanPath);
  const scanInstalled = useLibrary((s) => s.scanInstalled);
  const addOpen = useLibraryView((s) => s.addOpen);

  return (
    <>
      {detailId ? (
        <Suspense fallback={null}>
          <GameDetailView id={detailId} />
        </Suspense>
      ) : (
        <LibraryGridView />
      )}
      <Suspense fallback={null}>
        {scanPath ? <ScanPreviewDialog key={scanPath} path={scanPath} installed={scanInstalled} /> : null}
        {addOpen ? <AddGameDialog /> : null}
      </Suspense>
    </>
  );
}

function LibraryGridView() {
  const t = useT();
  const l = t.library;
  const load = useLibrary((s) => s.load);
  const games = useLibrary((s) => s.games);
  const query = useLibraryView((s) => s.query);
  const sort = useLibraryView((s) => s.sort);
  const setQuery = useLibraryView((s) => s.setQuery);
  const setSort = useLibraryView((s) => s.setSort);
  const setAddOpen = useLibraryView((s) => s.setAddOpen);
  const setStore = useLibraryView((s) => s.setStore);
  const [finding, setFinding] = useState(false);
  // Typing stays responsive; the grid catches up a frame later.
  const deferredQuery = useDeferredValue(query);
  // The store menu shows only while there are two sources or more.
  const sources = storeSources(games);
  const store = effectiveFilter(useLibraryView((s) => s.store), sources);
  // Memoised with the (memo) grid: the urgent render of a keystroke still has
  // the old deferred query, so it neither filters and sorts again nor redraws
  // the grid; only the deferred render does, once.
  const visible = useMemo(() => filterByStore(selectGames(games, deferredQuery, sort), store), [games, deferredQuery, sort, store]);
  const desktop = load !== "offline";
  // Known to be empty: the three ways in then stand under the drawing, not in the header as well.
  const empty = load !== "loading" && games.length === 0;
  const sourceName = (key: StoreFilter) => (key === "all" ? l.allStores : key === "other" ? l.otherSource : STORE_NAME[key].split(" ")[0]);

  return (
    <>
      <PageHeader
        title={t.shell.pages.library}
        actions={
          empty ? null : (
            <>
              <Button disabled={!desktop} onClick={() => setFinding(true)}>
                <StoreIcon />
                {l.findStores}
              </Button>
              <Button disabled={!desktop} onClick={() => setAddOpen(true)}>
                <FilePlus2 />
                {l.addGame}
              </Button>
              <Button disabled={!desktop} onClick={() => void pickAndScan()}>
                <FolderSearch />
                {l.scanFolder}
              </Button>
            </>
          )
        }
      />

      {/* One row at every width, as in the Game Catalog: only the search gives way. */}
      <div className="mt-6 mb-5 flex items-center gap-2">
        <div className="relative min-w-0 flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
          <Input
            type="search"
            aria-label={l.search}
            placeholder={l.search}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            disabled={games.length === 0}
            className="pl-9 @2xl:pr-32"
          />
          {games.length > 0 ? (
            <span aria-live="polite" className="pointer-events-none absolute top-1/2 right-3 hidden -translate-y-1/2 text-[12px] text-faint @2xl:block">
              <Rich
                text={l.count(games.length)}
                values={{
                  count: (
                    <span className="tabular-nums text-muted-foreground">
                      {visible.length === games.length ? "" : `${formatCount(visible.length)} / `}
                      {formatCount(games.length)}
                    </span>
                  ),
                }}
              />
            </span>
          ) : null}
        </div>
        {sources.length > 0 ? (
          <Select
            aria-label={l.storeFilter}
            className="w-auto min-w-[150px] shrink-0"
            value={store}
            onValueChange={(v) => setStore(v as StoreFilter)}
            options={sources.map((s) => ({
              value: s.key,
              label: s.key === "all" ? l.allStores : `${sourceName(s.key)} · ${formatCount(s.count)}`,
            }))}
          />
        ) : null}
        <Select
          aria-label={l.sorting}
          className="w-auto min-w-[158px] shrink-0"
          value={sort}
          onValueChange={(v) => setSort(v as LibrarySort)}
          options={LIBRARY_SORTS.map((s) => ({ value: s, label: l.sorts[s] }))}
          disabled={games.length === 0}
        />
      </div>

      {load === "loading" ? null : empty ? (
        <EmptyState
          icon={Gamepad2}
          art={desktop ? "library" : undefined}
          title={desktop ? l.emptyTitle : l.offlineTitle}
          description={
            desktop
              ? l.emptyBody
              : l.offlineBody
          }
        >
          {desktop ? (
            <div className="mt-5 flex flex-wrap justify-center gap-3">
              <Button variant="primary" onClick={() => void pickAndScan()}>
                <FolderSearch />
                {l.scanFolder}
              </Button>
              <Button onClick={() => setFinding(true)}>
                <StoreIcon />
                {l.findStores}
              </Button>
              <Button onClick={() => setAddOpen(true)}>
                <FilePlus2 />
                {l.addGame}
              </Button>
            </div>
          ) : null}
        </EmptyState>
      ) : visible.length === 0 ? (
        <EmptyState
          icon={sort === "favorites" && !deferredQuery ? Star : isStateSort(sort) && !deferredQuery ? CircleDashed : SearchX}
          title={
            deferredQuery ? l.noMatch : sort === "favorites" ? l.noFavorites : isStateSort(sort) ? l.noState[sort] : l.noMatch
          }
          description={
            deferredQuery
              ? l.noMatchBody(deferredQuery.trim())
              : sort === "favorites"
                ? l.noFavoritesBody
                : isStateSort(sort)
                  ? l.noStateBody
                  : l.noMatchBody("")
          }
        >
          {deferredQuery ? (
            <Button className="mt-5" onClick={() => setQuery("")}>
              {l.clearSearch}
            </Button>
          ) : null}
        </EmptyState>
      ) : (
        <GameGrid games={visible} />
      )}
      {finding ? <StoreFindDialog onClose={() => setFinding(false)} /> : null}
    </>
  );
}
