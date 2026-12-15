import { ChevronLeft, ChevronRight, Download, ExternalLink, Newspaper, RefreshCw, Search, Settings as SettingsIcon } from "lucide-react";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { useCatalog } from "@/app/catalog";
import { formatAgo } from "@/app/cloud";
import { refreshFeeds, useFeeds } from "@/app/feeds";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { CatalogView, initialMode } from "@/features/catalog";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { assetUrl, errorMessage, events, type FeedItem, type FeedMeta, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** Cards on every browsing page (4 rows × 2 columns); mirrors `pages::PAGE_SIZE`. */
const PAGE_SIZE = 8;
/** A local text filter lists matches in steps of this many ("Daha fazla"). */
const FILTER_STEP = 30;
const SEARCH_DELAY_MS = 250;
/** Deepest page the source can be asked for (mirrors `search::MAX_PAGE`). */
const MAX_PAGE = 50;
/** Details shown in digits: sizes and versions line up in `numeric`. Keys come from Rust (Turkish until it is translated too). */
const NUMERIC_DETAILS = new Set(["Boyut", "Sürüm", "Tarih", "Size", "Version", "Date"]);

/** Repack Oyunlar: the JSON catalog (default once it has a source) or the legacy RSS view. */
export function FeedsPage() {
  const t = useT();
  const catalogSources = useCatalog((s) => s.sources);
  const feeds = useFeeds((s) => s.feeds);
  const chosen = useCatalog((s) => s.mode);
  const setMode = useCatalog((s) => s.setMode);
  const mode = chosen ?? (catalogSources === null || feeds === null ? null : initialMode(catalogSources.length, feeds.length));

  return (
    <div className="mx-auto w-full max-w-[1600px]">
      <PageHeader
        title={t.shell.pages.feeds}
        actions={mode === null ? null : <Segmented label={t.catalog.modeLabel} options={t.catalog.modes} value={mode} onChange={setMode} />}
      />
      {mode === "catalog" ? <CatalogView /> : mode === "rss" ? <RssView /> : null}
    </div>
  );
}

/** The RSS / Atom / JSON Feed sources' releases (Step 3.5–4), kept until the catalog replaces it. */
function RssView() {
  const t = useT();
  const p = t.feeds.page;
  const feeds = useFeeds((s) => s.feeds);
  const revision = useFeeds((s) => s.revision);
  const refreshing = useFeeds((s) => s.refreshing);
  const openSettings = useUiStore((s) => s.openSettings);
  const cardDensity = useUiStore((s) => s.prefs.cardDensity);
  const setCardDensity = useUiStore((s) => s.setCardDensity);
  const compact = cardDensity === "compact";

  const [feedId, setFeedId] = useState<number | null>(null);
  const [searchText, setSearchText] = useState("");
  const [query, setQuery] = useState("");
  const [count, setCount] = useState(FILTER_STEP);
  // Results of searching the source's own site; `null` = showing the stored list.
  const [remote, setRemote] = useState<{ query: string; items: FeedItem[] } | null>(null);
  const [remoteBusy, setRemoteBusy] = useState(false);
  // Page 1 is the stored list; later pages are fetched live from the source and never stored.
  const [pageNo, setPageNo] = useState(1);
  const [pageItems, setPageItems] = useState<FeedItem[]>([]);
  const [pageBusy, setPageBusy] = useState(false);
  const listTop = useRef<HTMLDivElement>(null);
  const pageRequest = useRef(0);

  // The chosen source may have been removed in Settings meanwhile.
  useEffect(() => {
    if (feeds && feedId !== null && !feeds.some((f) => f.id === feedId)) setFeedId(null);
  }, [feeds, feedId]);
  const [items, setItems] = useState<FeedItem[]>([]);
  const [total, setTotal] = useState(0);
  const [loaded, setLoaded] = useState(false);

  // The search runs once typing pauses.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setQuery(searchText.trim());
      setCount(FILTER_STEP);
      backToFirstPage();
    }, SEARCH_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [searchText]);

  // Browsing: page 1 is exactly the first PAGE_SIZE stored releases (live pages continue after them).
  // Filtering: one request carries every match shown so far, so a refresh keeps the list in place.
  const limit = query === "" ? PAGE_SIZE : count;
  useEffect(() => {
    let cancelled = false;
    ipc.feeds
      // The page lists releases you can actually download; hiding rules from Settings apply silently.
      .items({ feedId, query, downloadableOnly: true, showHidden: false, offset: 0, limit })
      .then((page) => {
        if (cancelled) return;
        setItems(page.items);
        setTotal(page.total);
        setLoaded(true);
      })
      .catch((e: unknown) => {
        if (!cancelled) notify({ tone: "error", title: getT().feeds.notices.readFailed, message: errorMessage(e) });
      });
    return () => {
      cancelled = true;
    };
  }, [feedId, query, limit, revision]);

  const backToFirstPage = () => {
    pageRequest.current += 1; // a page still on its way is dropped
    setPageNo(1);
    setPageItems([]);
    setPageBusy(false);
  };

  // Covers of search results and live pages arrive after the cards.
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    const withCover = (list: FeedItem[], id: number, imagePath: string) =>
      list.some((i) => i.id === id) ? list.map((i) => (i.id === id ? { ...i, imagePath } : i)) : list;
    void events
      .onFeedCoverReady(({ id, imagePath }) => {
        setPageItems((list) => withCover(list, id, imagePath));
        setRemote((r) => (r === null ? r : { ...r, items: withCover(r.items, id, imagePath) }));
      })
      .then((unlisten) => {
        if (gone) unlisten();
        else off = unlisten;
      });
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const changeFilter = <T,>(set: (value: T) => void) => (value: T) => {
    set(value);
    setCount(FILTER_STEP);
    setRemote(null);
    backToFirstPage();
  };

  const goToPage = (target: number) => {
    if (pageBusy || target < 1 || target > MAX_PAGE || target === pageNo) return;
    const scrollUp = () =>
      listTop.current?.scrollIntoView({
        behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
        block: "start",
      });
    if (target === 1) {
      backToFirstPage();
      scrollUp();
      return;
    }
    const request = ++pageRequest.current;
    setPageBusy(true);
    ipc.feeds
      .fetchPage(feedId, target)
      .then((found) => {
        if (request !== pageRequest.current) return;
        setPageItems(found);
        setPageNo(target);
        scrollUp();
      })
      .catch((err: unknown) => {
        if (request === pageRequest.current) notify({ tone: "error", title: getT().feeds.notices.pageFailed, message: errorMessage(err) });
      })
      .finally(() => {
        if (request === pageRequest.current) setPageBusy(false);
      });
  };

  const canSearchSource = feeds?.some((f) => f.searchUrlTemplate !== null && (feedId === null || f.id === feedId)) ?? false;
  const searchSource = (e?: FormEvent) => {
    e?.preventDefault();
    const text = searchText.trim();
    if (!canSearchSource || text === "" || remoteBusy) return;
    setRemoteBusy(true);
    ipc.feeds
      .searchRemote(text, feedId)
      .then((found) => {
        backToFirstPage(); // the search replaced the cards a fetched page held
        setRemote({ query: text, items: found });
      })
      .catch((err: unknown) => notify({ tone: "error", title: getT().feeds.notices.searchFailed, message: errorMessage(err) }))
      .finally(() => setRemoteBusy(false));
  };

  const noSources = feeds !== null && feeds.length === 0;

  return (
    <>
      {noSources ? (
        <EmptyState
          className="mt-7"
          icon={Newspaper}
          title={t.feeds.notices.noSources}
          description={p.noSourcesBody}
        >
          <Button className="mt-5" onClick={() => openSettings("feeds")}>
            <SettingsIcon />
            {p.addSource}
          </Button>
        </EmptyState>
      ) : (
        <>
          <div className="mt-6 flex flex-wrap items-center gap-x-3 gap-y-3">
            <form onSubmit={searchSource} className="flex w-full max-w-[460px] items-center gap-2">
              <div className="relative min-w-0 flex-1">
                <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
                <Input
                  type="search"
                  aria-label={p.searchLabel}
                  placeholder={p.searchPlaceholder}
                  value={searchText}
                  onChange={(e) => {
                    setSearchText(e.target.value);
                    if (e.target.value.trim() === "") setRemote(null);
                  }}
                  className="pl-9"
                />
              </div>
              {canSearchSource && searchText.trim() !== "" ? (
                <Button type="submit" size="sm" variant="secondary" disabled={remoteBusy} title={p.searchSourceTitle}>
                  {remoteBusy ? p.searching : p.searchSource}
                </Button>
              ) : null}
            </form>
            <Select
              aria-label={p.source}
              className="w-auto max-w-[240px]"
              value={feedId === null ? "" : String(feedId)}
              onValueChange={(v) => changeFilter(setFeedId)(v === "" ? null : Number(v))}
              options={[{ value: "", label: p.allSources }, ...(feeds ?? []).map((f) => ({ value: String(f.id), label: f.title }))]}
            />
            <Button size="sm" disabled={refreshing} onClick={() => void refreshFeeds()}>
              <RefreshCw className={cn(refreshing && "animate-spin")} aria-hidden />
              {p.refresh}
            </Button>
            <div className="ml-auto">
              <Segmented label={p.cardDensity} options={t.common.density} value={cardDensity} onChange={setCardDensity} />
            </div>
          </div>

          <div ref={listTop} className="scroll-mt-4" />
          {remote !== null ? (
            <p aria-live="polite" className="mt-4 flex flex-wrap items-center gap-x-2 text-[13px] text-muted-foreground">
              <span>
                <Rich text={p.remoteResults} values={{ query: remote.query, count: <span className="numeric">{remote.items.length}</span> }} />
              </span>
              <button
                type="button"
                onClick={() => {
                  setRemote(null);
                  backToFirstPage();
                }}
                className="rounded text-foreground underline underline-offset-2 outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                {p.backToList}
              </button>
            </p>
          ) : null}

          {remote !== null ? (
            remote.items.length === 0 ? (
              <EmptyState className="mt-6" icon={Newspaper} title={p.noRemote} description={p.noRemoteBody} />
            ) : (
              <ul className={cn("mt-4 grid grid-cols-1 xl:grid-cols-2", compact ? "gap-2" : "gap-3")}>
                {remote.items.map((item) => (
                  <ItemCard key={item.id} item={item} compact={compact} />
                ))}
              </ul>
            )
          ) : pageNo >= 2 ? (
            pageItems.length === 0 ? (
              <EmptyState className="mt-6" icon={Newspaper} title={p.emptyPage} description={p.emptyPageBody} />
            ) : (
              <ul className={cn("mt-5 grid grid-cols-1 transition-opacity xl:grid-cols-2", compact ? "gap-2" : "gap-3", pageBusy && "opacity-60")}>
                {pageItems.map((item) => (
                  <ItemCard key={item.id} item={item} compact={compact} />
                ))}
              </ul>
            )
          ) : loaded && items.length === 0 ? (
            <EmptyState
              className="mt-6"
              icon={Newspaper}
              title={p.nothing}
              description={
                query === "" && feedId === null
                  ? p.nothingBody
                  : p.nothingFiltered
              }
            />
          ) : (
            <ul className={cn("mt-5 grid grid-cols-1 xl:grid-cols-2", compact ? "gap-2" : "gap-3")}>
              {items.map((item) => (
                <ItemCard key={item.id} item={item} compact={compact} />
              ))}
            </ul>
          )}

          {remote === null && query !== "" && items.length < total ? (
            <div className="mt-5 flex justify-center">
              <Button onClick={() => setCount((c) => c + FILTER_STEP)}>{p.more(total - items.length)}</Button>
            </div>
          ) : null}
          {remote === null && query === "" && !noSources ? (
            <Pager page={pageNo} busy={pageBusy} atEnd={pageNo >= 2 && pageItems.length < PAGE_SIZE} onGo={goToPage} />
          ) : null}
        </>
      )}
    </>
  );
}

/** Previous · three page numbers around the current one · next. Page 1 is the stored list. */
function Pager({ page, busy, atEnd, onGo }: { page: number; busy: boolean; atEnd: boolean; onGo: (page: number) => void }) {
  const first = Math.max(1, Math.min(page - 1, MAX_PAGE - 2));
  const numbers = [first, first + 1, first + 2];
  const p = useT().feeds.page;
  return (
    <nav aria-label={p.pages} className="mt-6 flex flex-wrap items-center justify-center gap-1.5 pb-2">
      <Button size="sm" variant="ghost" disabled={busy || page <= 1} onClick={() => onGo(page - 1)}>
        <ChevronLeft aria-hidden />
        {p.previous}
      </Button>
      {numbers.map((n) => (
        <Button
          key={n}
          size="sm"
          variant={n === page ? "primary" : "ghost"}
          aria-current={n === page ? "page" : undefined}
          disabled={busy}
          onClick={() => onGo(n)}
          className="numeric min-w-9"
        >
          {n === page ? p.pageN(n) : n}
        </Button>
      ))}
      <Button size="sm" variant="ghost" disabled={busy || page >= MAX_PAGE || atEnd} onClick={() => onGo(page + 1)}>
        {p.next}
        <ChevronRight aria-hidden />
      </Button>
    </nav>
  );
}

function ItemCard({ item, compact }: { item: FeedItem; compact: boolean }) {
  const p = useT().feeds.page;
  const [broken, setBroken] = useState(false);
  const image = broken ? null : assetUrl(item.imagePath);
  const open = () => {
    ipc.feeds.openItem(item.id).catch((e: unknown) => notify({ tone: "error", title: getT().feeds.notices.openFailed, message: errorMessage(e) }));
  };
  // Only the id leaves the webview; the confirmation dialog opens from the Rust event.
  const sendToTorrent = () => {
    ipc.feeds.download(item.id).catch((e: unknown) => notify({ tone: "error", title: getT().feeds.notices.sendFailed, message: errorMessage(e) }));
  };

  return (
    <li className={cn("card-edge flex h-full rounded-[14px] border border-card-border bg-surface", compact ? "gap-3 p-3" : "gap-4 p-4")}>
      <div
        className={cn(
          "grid shrink-0 place-items-center self-start overflow-hidden rounded-lg border border-hairline bg-elevated",
          compact ? "h-[120px] w-20 sm:h-[144px] sm:w-24" : "h-[168px] w-28 sm:h-[192px] sm:w-32",
        )}
      >
        {image ? (
          <img src={image} alt="" loading="lazy" onError={() => setBroken(true)} className="h-full w-full object-cover" />
        ) : (
          <Newspaper className="size-6 text-faint" strokeWidth={1.5} aria-hidden />
        )}
      </div>
      <div className="flex min-w-0 flex-1 flex-col">
        <p className="flex flex-wrap items-center gap-x-2 text-[12px] text-faint">
          <span className="truncate text-muted-foreground">{item.feedTitle}</span>
          {item.publishedAt !== null ? <span className="numeric">{formatAgo(item.publishedAt)}</span> : null}
        </p>
        <h2 className={cn("leading-snug font-medium text-pretty text-foreground select-text", compact ? "mt-0.5 text-[14px]" : "mt-1 text-[15px]")}>
          {item.title}
        </h2>
        {item.meta.length > 0 ? (
          <ul className={cn("flex flex-wrap gap-1.5", compact ? "mt-1.5" : "mt-2")} aria-label={p.details}>
            {item.meta.map((m) => (
              <MetaChip key={m.key} meta={m} />
            ))}
          </ul>
        ) : null}
        {item.summary ? (
          <p className={cn("text-muted-foreground select-text", compact ? "mt-1.5 line-clamp-2 text-[12.5px] leading-snug" : "mt-2 line-clamp-3 text-[13px] leading-relaxed")}>
            {item.summary}
          </p>
        ) : null}
        <div className={cn("mt-auto flex flex-wrap items-center gap-2 pt-3", compact && "pt-2")}>
          {item.download ? (
            <Button size="sm" variant="primary" onClick={sendToTorrent}>
              <Download aria-hidden />
              {p.sendToTorrent}
            </Button>
          ) : null}
          {item.hasLink ? (
            <Button size="sm" variant="secondary" onClick={open}>
              <ExternalLink aria-hidden />
              {p.goToSource}
            </Button>
          ) : null}
          {item.matches.map((m) => (
            <span key={m} className="rounded-md border border-brand/30 bg-brand/10 px-2 py-0.5 text-[12px] text-foreground">
              {m}
            </span>
          ))}
        </div>
      </div>
    </li>
  );
}

function MetaChip({ meta }: { meta: FeedMeta }) {
  return (
    <li className="inline-flex max-w-full items-baseline gap-1.5 rounded-md border border-hairline bg-elevated px-2 py-0.5 text-[12px]" title={`${meta.key}: ${meta.value}`}>
      <span className="shrink-0 text-faint">{meta.key}</span>
      <span className={cn("min-w-0 truncate text-foreground", NUMERIC_DETAILS.has(meta.key) && "numeric")}>{meta.value}</span>
    </li>
  );
}
