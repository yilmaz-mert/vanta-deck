import { Boxes, Check, ChevronLeft, ChevronRight, CircleAlert, Download, ExternalLink, Gamepad2, RefreshCw, RotateCcw, Search, Settings2, Sparkles } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { refreshCatalog, useCatalog } from "@/app/catalog";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { dateFormat, formatCount, getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { formatBytes } from "@/lib/format";
import { assetUrl, type CatalogItem, type CatalogSort, errorMessage, ipc, type LibraryMatch } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import {
  buildQuery,
  cardAction,
  changeFilter,
  DEFAULT_FILTER,
  pageCount,
  pageWindow,
  SEARCH_DELAY_MS,
  SORTS,
} from "./catalog-view";
import { useCatalogCovers } from "./useCatalogCovers";

/** At most this many hoster links on a card without a magnet. */
const MAX_LINKS_SHOWN = 3;

/** The Repack Oyunlar list: instant local search over the user's JSON catalogs. */
export function CatalogView() {
  const t = useT();
  const p = t.catalog.page;
  const sources = useCatalog((s) => s.sources);
  const loadError = useCatalog((s) => s.loadError);
  const revision = useCatalog((s) => s.revision);
  const refreshing = useCatalog((s) => s.refreshing);
  const openSettings = useUiStore((s) => s.openSettings);

  const [text, setText] = useState("");
  const [filter, setFilter] = useState(DEFAULT_FILTER);
  const [items, setItems] = useState<CatalogItem[]>([]);
  const [total, setTotal] = useState(0);
  const [loaded, setLoaded] = useState(false);
  /** Why the list could not be read; it would not be what the filters ask for. */
  const [readError, setReadError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const listTop = useRef<HTMLDivElement>(null);

  const enabled = (sources ?? []).filter((s) => s.enabled);

  // Typing pauses briefly, then the local search runs (no Enter needed).
  useEffect(() => {
    const timer = window.setTimeout(() => {
      setFilter((f) => (f.text === text.trim() ? f : changeFilter(f, { text: text.trim() })));
    }, SEARCH_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [text]);

  // A chosen source may have been switched off or removed in Settings meanwhile.
  useEffect(() => {
    if (sources && filter.sourceId !== null && !sources.some((s) => s.id === filter.sourceId && s.enabled)) {
      setFilter((f) => changeFilter(f, { sourceId: null }));
    }
  }, [sources, filter.sourceId]);

  useEffect(() => {
    let cancelled = false;
    ipc.catalog
      .query(buildQuery(filter))
      .then((page) => {
        if (cancelled) return;
        setItems(page.items);
        setTotal(page.total);
        setLoaded(true);
        setReadError(null);
      })
      .catch((e: unknown) => {
        if (!cancelled) setReadError(errorMessage(e));
      });
    return () => {
      cancelled = true;
    };
  }, [filter, revision, attempt]);

  useCatalogCovers(items, setItems, revision);

  const goToPage = (page: number) => {
    setFilter((f) => ({ ...f, page }));
    listTop.current?.scrollIntoView({
      behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
      block: "start",
    });
  };

  const readAgain = () => {
    setReadError(null);
    setLoaded(false);
    setAttempt((n) => n + 1);
  };

  if (sources === null) {
    return loadError === null ? null : (
      <ReadFailed
        message={loadError}
        onRetry={() => {
          readAgain();
          void useCatalog.getState().load();
        }}
      />
    );
  }
  if (sources.length === 0) {
    return (
      <EmptyState className="mt-7" icon={Boxes} title={p.noSources} description={p.noSourcesBody}>
        <Button className="mt-5" onClick={() => openSettings("catalog")}>
          <Settings2 aria-hidden />
          {p.addSource}
        </Button>
      </EmptyState>
    );
  }
  if (enabled.length === 0) {
    return (
      <EmptyState className="mt-7" icon={Boxes} title={p.allOff} description={p.allOffBody}>
        <Button className="mt-5" onClick={() => openSettings("catalog")}>
          <Settings2 aria-hidden />
          {p.openSettings}
        </Button>
      </EmptyState>
    );
  }

  const pages = pageCount(total);

  return (
    <>
      <div className="mt-6 flex flex-wrap items-center gap-x-3 gap-y-3">
        <div className="relative w-full max-w-[420px]">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
          <Input
            type="search"
            aria-label={p.searchLabel}
            placeholder={p.searchPlaceholder}
            value={text}
            onChange={(e) => setText(e.target.value)}
            className="pl-9"
          />
        </div>
        <Select
          aria-label={p.sort}
          className="w-auto min-w-[150px]"
          value={filter.sort}
          onValueChange={(v) => setFilter((f) => changeFilter(f, { sort: v as CatalogSort }))}
          options={SORTS.map((s) => ({ value: s, label: p.sorts[s] }))}
        />
        <label className="flex cursor-pointer items-center gap-2 text-[13px] text-muted-foreground select-none">
          <Switch checked={filter.onlyMagnet} onCheckedChange={(onlyMagnet) => setFilter((f) => changeFilter(f, { onlyMagnet }))} />
          {p.onlyMagnet}
        </label>
        <div className="ml-auto flex items-center gap-3">
          <span aria-live="polite" className="text-[13px] text-muted-foreground">
            <Rich text={p.total} values={{ count: <span className="numeric text-foreground">{formatCount(total)}</span> }} />
          </span>
          <Button size="sm" disabled={refreshing} onClick={() => void refreshCatalog()}>
            <RefreshCw className={cn(refreshing && "animate-spin")} aria-hidden />
            {p.refresh}
          </Button>
        </div>
      </div>

      {enabled.length > 1 ? (
        <div role="group" aria-label={p.sources} className="mt-3 flex flex-wrap gap-1.5">
          {[{ id: null, name: p.all }, ...enabled.map((s) => ({ id: s.id, name: s.name }))].map((s) => (
            <SourceChip
              key={s.id ?? "all"}
              label={s.name}
              active={filter.sourceId === s.id}
              onClick={() => setFilter((f) => changeFilter(f, { sourceId: s.id }))}
            />
          ))}
        </div>
      ) : null}

      <div ref={listTop} className="scroll-mt-4" />
      {readError !== null ? (
        <ReadFailed message={readError} onRetry={readAgain} />
      ) : !loaded ? (
        <ul aria-hidden className="mt-5 grid grid-cols-2 gap-3 @2xl:grid-cols-3 @4xl:grid-cols-4 @6xl:grid-cols-6">
          {Array.from({ length: 12 }, (_, i) => (
            <li key={i} className="card-edge rounded-[14px] border border-card-border bg-surface p-2.5">
              <div className="aspect-[2/3] w-full animate-pulse rounded-[10px] bg-elevated" />
              <div className="mt-3 h-3 w-2/3 animate-pulse rounded bg-elevated" />
              <div className="mt-2 mb-1 h-3 w-1/3 animate-pulse rounded bg-elevated" />
            </li>
          ))}
        </ul>
      ) : items.length === 0 ? (
        <EmptyState className="mt-6" icon={Search} title={p.nothing} description={p.nothingBody} />
      ) : (
        <ul className="mt-5 grid grid-cols-2 gap-3 @2xl:grid-cols-3 @4xl:grid-cols-4 @6xl:grid-cols-6">
          {items.map((item) => (
            <CatalogCard key={item.id} item={item} />
          ))}
        </ul>
      )}

      {loaded && readError === null && pages > 1 ? <Pager page={filter.page} pages={pages} onGo={goToPage} /> : null}
    </>
  );
}

/** In place of the list: what went wrong, and another try. */
function ReadFailed({ message, onRetry }: { message: string; onRetry: () => void }) {
  const t = useT();
  return (
    <EmptyState className="mt-6" icon={CircleAlert} title={t.catalog.notices.readFailed} description={message}>
      <Button className="mt-5" onClick={onRetry}>
        <RotateCcw aria-hidden />
        {t.common.retry}
      </Button>
    </EmptyState>
  );
}

function SourceChip({ label, active, onClick }: { label: string; active: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={cn(
        "h-7 max-w-[220px] truncate rounded-md border px-2.5 text-[12.5px] transition-colors duration-150 outline-none focus-visible:ring-2 focus-visible:ring-ring",
        active ? "border-brand/40 bg-brand/10 font-medium text-foreground" : "border-hairline text-muted-foreground hover:text-foreground",
      )}
    >
      {label}
    </button>
  );
}

function Pager({ page, pages, onGo }: { page: number; pages: number; onGo: (page: number) => void }) {
  const p = useT().catalog.page;
  return (
    <nav aria-label={p.pages} className="mt-6 flex flex-wrap items-center justify-center gap-1.5 pb-2">
      <Button size="sm" variant="ghost" disabled={page <= 1} onClick={() => onGo(page - 1)}>
        <ChevronLeft aria-hidden />
        {p.previous}
      </Button>
      {pageWindow(page, pages).map((n) => (
        <Button
          key={n}
          size="sm"
          variant={n === page ? "primary" : "ghost"}
          aria-current={n === page ? "page" : undefined}
          aria-label={p.pageOf(n, pages)}
          onClick={() => n !== page && onGo(n)}
          className="numeric min-w-9"
        >
          {n}
        </Button>
      ))}
      <Button size="sm" variant="ghost" disabled={page >= pages} onClick={() => onGo(page + 1)}>
        {p.next}
        <ChevronRight aria-hidden />
      </Button>
      <span className="numeric ml-2 text-[12px] text-faint">{p.pageOf(page, pages)}</span>
    </nav>
  );
}

function CatalogCard({ item }: { item: CatalogItem }) {
  const p = useT().catalog.page;
  const [loadedSrc, setLoadedSrc] = useState<string | null>(null);
  const [broken, setBroken] = useState(false);
  const src = broken ? null : assetUrl(item.coverPath);
  const showing = src !== null && loadedSrc === src;
  // Skeleton while the lookup or the file is on its way; the title plate once we know there is none.
  const waiting = src !== null ? !showing : !item.coverChecked && !broken;
  const size = item.fileSize ?? (item.fileSizeBytes !== null ? formatBytes(item.fileSizeBytes) : null);
  const action = cardAction(item);

  const send = () => {
    ipc.catalog.download(item.id).catch((e: unknown) => notify({ tone: "error", title: getT().catalog.notices.sendFailed, message: errorMessage(e) }));
  };
  const open = (index: number) => {
    ipc.catalog.openLink(item.id, index).catch((e: unknown) => notify({ tone: "error", title: getT().catalog.notices.openFailed, message: errorMessage(e) }));
  };

  return (
    <li className="card-edge flex h-full min-w-0 flex-col rounded-[14px] border border-card-border bg-surface p-2.5">
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-[10px] border border-hairline bg-elevated">
        {src !== null ? (
          <img
            key={src}
            src={src}
            alt=""
            loading="lazy"
            decoding="async"
            onLoad={() => setLoadedSrc(src)}
            onError={() => setBroken(true)}
            className={cn("absolute inset-0 h-full w-full object-cover transition-opacity duration-300 ease-out", showing ? "opacity-100" : "opacity-0")}
          />
        ) : null}
        {waiting ? <div aria-hidden className="absolute inset-0 animate-pulse bg-elevated-hover/60" /> : null}
        {!waiting && !showing ? (
          <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 p-4 text-center">
            <Gamepad2 className="size-6 text-faint" strokeWidth={1.5} aria-hidden />
            <span className="line-clamp-3 text-[12px] leading-snug text-faint">{item.cleanTitle}</span>
          </div>
        ) : null}
        <MatchBadge match={item.libraryMatch} />
      </div>

      <div className="flex min-w-0 flex-1 flex-col px-1 pt-2.5">
        <p className="flex min-w-0 items-center gap-1.5 text-[11.5px] text-faint">
          <span className="min-w-0 truncate rounded border border-hairline px-1.5 leading-[18px] text-muted-foreground">{item.sourceName}</span>
          {item.uploadTs !== null ? (
            <span className="numeric shrink-0">{dateFormat({ dateStyle: "medium" }).format(new Date(item.uploadTs * 1000))}</span>
          ) : null}
        </p>
        <h2 className="mt-1.5 line-clamp-2 text-[13.5px] leading-snug font-medium text-pretty text-foreground select-text" title={item.title}>
          {item.cleanTitle}
        </h2>
        <p className="mt-1 flex min-w-0 flex-wrap gap-x-2 text-[12px] text-muted-foreground">
          {item.versionHint ? (
            <span className="numeric min-w-0 truncate" title={item.versionHint}>
              {item.versionHint}
            </span>
          ) : null}
          {size !== null ? <span className="numeric shrink-0">{size}</span> : <span className="text-faint">{p.unknownSize}</span>}
        </p>
        <div className="mt-auto flex flex-col gap-1.5 pt-3">
          {action === "torrent" ? (
            <Button size="sm" variant="primary" className="w-full" onClick={send}>
              <Download aria-hidden />
              {p.sendToTorrent}
            </Button>
          ) : action === "links" ? (
            item.directHosts.slice(0, MAX_LINKS_SHOWN).map((host, index) => (
              <Button
                key={`${host}-${index}`}
                size="sm"
                variant="secondary"
                className="w-full justify-start"
                aria-label={p.openLinkOn(host)}
                title={p.openLinkOn(host)}
                onClick={() => open(index)}
              >
                <ExternalLink aria-hidden />
                <span className="min-w-0 truncate">{item.directHosts.length === 1 ? p.openLink : host}</span>
              </Button>
            ))
          ) : (
            <Button size="sm" variant="secondary" className="w-full" disabled>
              {p.noLink}
            </Button>
          )}
        </div>
      </div>
    </li>
  );
}

function MatchBadge({ match }: { match: LibraryMatch }) {
  const p = useT().catalog.page;
  if (match === "none") return null;
  const update = match === "possibleUpdate";
  return (
    <span
      title={update ? p.updateTitle : undefined}
      className={cn(
        "absolute top-2 left-2 inline-flex max-w-[calc(100%-1rem)] items-center gap-1 rounded-md border px-1.5 py-0.5 text-[11px] font-medium",
        update ? "border-transparent bg-brand-strong text-primary-foreground" : "border-hairline bg-surface/90 text-foreground",
      )}
    >
      {update ? <Sparkles className="size-3 shrink-0" aria-hidden /> : <Check className="size-3 shrink-0 text-brand-alt" aria-hidden />}
      <span className="truncate">{update ? p.update : p.installed}</span>
    </span>
  );
}
