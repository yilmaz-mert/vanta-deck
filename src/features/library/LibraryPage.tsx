import { FilePlus2, FolderSearch, Gamepad2, Search, SearchX, Star } from "lucide-react";
import { lazy, Suspense, useDeferredValue } from "react";
import { LIBRARY_SORTS, pickAndScan, selectGames, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PageHeader } from "@/components/ui/page-header";
import { Segmented } from "@/components/ui/segmented";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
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
  const cardDensity = useUiStore((s) => s.prefs.cardDensity);
  const setCardDensity = useUiStore((s) => s.setCardDensity);
  // Typing stays responsive; the grid catches up a frame later.
  const deferredQuery = useDeferredValue(query);
  const visible = selectGames(games, deferredQuery, sort);
  const desktop = load !== "offline";

  return (
    <>
      <PageHeader
        title={l.title}
        description={l.description}
        meta={
          games.length > 0 ? (
            <span className="numeric rounded-md border border-hairline px-1.5 py-0.5 text-[12px] text-muted-foreground">
              {games.length}
            </span>
          ) : null
        }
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

      <div className="mt-6 mb-5 flex flex-wrap items-center gap-3">
        <label className="relative w-full max-w-sm">
          <span className="sr-only">{l.search}</span>
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            disabled={games.length === 0}
            placeholder={l.search}
            className="h-9 w-full rounded-lg border border-hairline bg-surface pr-3 pl-9 text-[13px] text-foreground outline-none select-text placeholder:text-faint hover:border-hairline-strong focus-visible:border-brand focus-visible:ring-2 focus-visible:ring-ring/40 disabled:cursor-not-allowed disabled:opacity-60"
          />
        </label>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <Segmented label={l.cardDensity} options={t.common.density} value={cardDensity} onChange={setCardDensity} />
          <div role="radiogroup" aria-label={l.sorting} className="flex rounded-lg border border-hairline bg-surface p-0.5">
            {LIBRARY_SORTS.map((option) => (
              <button
                key={option}
                type="button"
                role="radio"
                aria-checked={sort === option}
                disabled={games.length === 0}
                onClick={() => setSort(option)}
                className={cn(
                  "inline-flex h-7 items-center gap-1.5 rounded-md px-2.5 text-[12px] outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed",
                  sort === option ? "bg-elevated text-foreground" : "text-muted-foreground hover:text-foreground",
                )}
              >
                {option === "favorites" ? <Star className="size-3" aria-hidden /> : null}
                {l.sorts[option]}
              </button>
            ))}
          </div>
        </div>
      </div>

      {load === "loading" ? null : games.length === 0 ? (
        <EmptyState
          icon={Gamepad2}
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
