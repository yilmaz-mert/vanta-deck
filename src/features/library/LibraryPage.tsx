import { FilePlus2, FolderSearch, Gamepad2, Search, SearchX, Star } from "lucide-react";
import { lazy, Suspense, useDeferredValue } from "react";
import { LIBRARY_SORTS, type LibrarySort, pickAndScan, selectGames, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Select } from "@/components/ui/select";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { GameGrid } from "./GameGrid";
import { useLibraryView } from "./library-view";

const GameDetailView = lazy(() => import("./GameDetailView").then((m) => ({ default: m.GameDetailView })));
const ScanPreviewDialog = lazy(() => import("./ScanPreviewDialog").then((m) => ({ default: m.ScanPreviewDialog })));
const AddGameDialog = lazy(() => import("./AddGameDialog").then((m) => ({ default: m.AddGameDialog })));

export function LibraryPage() {
  const detailId = useUiStore((s) => s.detailGameId);
  const scanPath = useLibrary((s) => s.scanPath);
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
        {scanPath ? <ScanPreviewDialog key={scanPath} path={scanPath} /> : null}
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
  // Typing stays responsive; the grid catches up a frame later.
  const deferredQuery = useDeferredValue(query);
  const visible = selectGames(games, deferredQuery, sort);
  const desktop = load !== "offline";

  return (
    <>
      <PageHeader
        title={l.title}
        description={l.description}
        actions={
          <>
            <Button disabled={!desktop} onClick={() => setAddOpen(true)}>
              <FilePlus2 />
              {l.addGame}
            </Button>
            <Button variant="primary" disabled={!desktop} onClick={() => void pickAndScan()}>
              <FolderSearch />
              {l.scanFolder}
            </Button>
          </>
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
                    <span className="numeric text-muted-foreground">
                      {visible.length === games.length ? "" : `${formatCount(visible.length)} / `}
                      {formatCount(games.length)}
                    </span>
                  ),
                }}
              />
            </span>
          ) : null}
        </div>
        <Select
          aria-label={l.sorting}
          className="w-auto min-w-[158px] shrink-0"
          value={sort}
          onValueChange={(v) => setSort(v as LibrarySort)}
          options={LIBRARY_SORTS.map((s) => ({ value: s, label: l.sorts[s] }))}
          disabled={games.length === 0}
        />
      </div>

      {load === "loading" ? null : games.length === 0 ? (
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
            <div className="mt-5 flex gap-3">
              <Button variant="primary" onClick={() => void pickAndScan()}>
                <FolderSearch />
                {l.scanFolder}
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
          icon={sort === "favorites" && !deferredQuery ? Star : SearchX}
          title={sort === "favorites" && !deferredQuery ? l.noFavorites : l.noMatch}
          description={
            sort === "favorites" && !deferredQuery
              ? l.noFavoritesBody
              : l.noMatchBody(deferredQuery.trim())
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
    </>
  );
}
