import { AnimatePresence, motion } from "framer-motion";
import { ChevronDown, CircleDashed, FilePlus2, FolderSearch, Gamepad2, Plus, SearchX, Star, Store as StoreIcon } from "lucide-react";
import { lazy, Suspense, useDeferredValue, useMemo, useState } from "react";
import { useCoverKey } from "@/app/cover-key";
import { isStateSort, LIBRARY_SORTS, type LibrarySort, pickAndScan, selectGames, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { SearchField } from "@/components/ui/search-field";
import { Menu, MenuItem } from "@/components/ui/menu";
import { PageHeader } from "@/components/ui/page-header";
import { Select } from "@/components/ui/select";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { suggestedCovers } from "@/lib/cover-key";
import { DUR, EASE_OUT } from "@/lib/motion";
import { effectiveFilter, filterByStore, STORE_NAME, type StoreFilter, storeSources } from "@/lib/stores";
import { CoverKeyLine } from "./CoverKeyLine";
import { GameGrid } from "./GameGrid";
import { useLibraryView } from "./library-view";
import { StartChoices } from "./StartChoices";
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
      </Suspense>
      {/* Its own boundary: loading it must not hide the scan that stays open behind it. */}
      <Suspense fallback={null}>{addOpen ? <AddGameDialog /> : null}</Suspense>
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
  // The suggestion stays under its own window, so the page behind does not move until that is closed.
  const closed = useUiStore((s) => s.prefs.coverLineClosed);
  const suggested = useLibrary((s) => suggestedCovers(s.games, { keyStored: s.sgdbConfigured, looking: s.artwork !== null, closed }));
  const asking = useCoverKey((s) => s.reason === "covers");
  const [line, setLine] = useState(suggested);
  if (line !== suggested && !asking) setLine(suggested);
  const desktop = load !== "offline";
  // Known to be empty: only the first step stands on the page. Its buttons, the search and the sorting come with the first game.
  const empty = load !== "loading" && games.length === 0;
  const onlySome = sort === "favorites" || isStateSort(sort);
  const sourceName = (key: StoreFilter) => (key === "all" ? l.allStores : key === "other" ? l.otherSource : STORE_NAME[key].split(" ")[0]);

  return (
    <>
      <PageHeader
        title={t.shell.pages.library}
        actions={
          empty ? null : (
            // Three ways to one thing, and seldom needed once the games are there: the search leads on this page.
            <Menu
              trigger={
                <Button disabled={!desktop}>
                  <Plus />
                  {l.addGame}
                  <ChevronDown className="-mr-1 text-muted-foreground" />
                </Button>
              }
            >
              <MenuItem icon={StoreIcon} onSelect={() => setFinding(true)}>
                {l.findStores}
              </MenuItem>
              <MenuItem icon={FolderSearch} onSelect={() => void pickAndScan()}>
                {l.scanFolder}
              </MenuItem>
              <MenuItem icon={FilePlus2} onSelect={() => setAddOpen(true)}>
                {l.pickGameFile}
              </MenuItem>
            </Menu>
          )
        }
      />

      {/* One row at every width, as in the Game Catalog: only the search gives way. */}
      {empty ? null : (
        <div className="mt-6 mb-5 flex items-center gap-2">
          <SearchField
            className="flex-1"
            label={l.search}
            value={query}
            onChange={setQuery}
            disabled={games.length === 0}
            aside={
              games.length > 0 ? (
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
              ) : null
            }
          />
          {sources.length > 0 ? (
            <Select
              aria-label={l.storeFilter}
              className="w-auto min-w-[150px] shrink-0"
              value={store}
              narrows={store !== "all"}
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
            narrows={onlySome}
            onValueChange={(v) => setSort(v as LibrarySort)}
            options={LIBRARY_SORTS.map((s) => ({ value: s, label: l.sorts[s], group: s === "favorites" || isStateSort(s) ? l.showOnly : l.sortBy }))}
            disabled={games.length === 0}
          />
        </div>
      )}

      {load === "loading" ? null : empty ? (
        <EmptyState
          icon={Gamepad2}
          art={desktop ? "library" : undefined}
          className="mt-6"
          title={desktop ? l.start.title : l.offlineTitle}
          description={desktop ? l.start.body : l.offlineBody}
        >
          {desktop ? <StartChoices className="mt-5" onFind={() => setFinding(true)} /> : null}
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
          <div className="mt-5 flex flex-wrap justify-center gap-3">
            {deferredQuery ? <Button onClick={() => setQuery("")}>{t.common.clearSearch}</Button> : null}
            {onlySome || store !== "all" ? (
              <Button
                onClick={() => {
                  setQuery("");
                  setStore("all");
                  if (onlySome) setSort("recent");
                }}
              >
                {l.showEvery}
              </Button>
            ) : null}
          </div>
        </EmptyState>
      ) : (
        <>
          <AnimatePresence initial={false} mode="popLayout">
            {line > 0 ? (
              <motion.div key="covers" exit={{ opacity: 0 }} transition={{ duration: DUR.fast }} className="mb-5">
                <CoverKeyLine missing={line} />
              </motion.div>
            ) : null}
          </AnimatePresence>
          {/* The covers move up as the line goes. Measured only then: not on every scroll. */}
          <motion.div layout="position" layoutDependency={line > 0} transition={{ duration: DUR.base, ease: EASE_OUT }}>
            <GameGrid games={visible} />
          </motion.div>
        </>
      )}
      {finding ? <StoreFindDialog onClose={() => setFinding(false)} /> : null}
    </>
  );
}
