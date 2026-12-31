import { ArrowUp, Boxes, Check, ChevronLeft, ChevronRight, CircleAlert, Download, ExternalLink, EyeOff, HardDrive, type LucideIcon, RefreshCw, RotateCcw, Search, Settings2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { openCatalogTool, refreshCatalog, useCatalog } from "@/app/catalog";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { CoverPlate } from "@/components/game/GameCover";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { CARD } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { dateFormat, formatCount, getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { formatBytes, formatSizeText } from "@/lib/format";
import { assetUrl, type CatalogItem, type CatalogSort, type CatalogSource, errorMessage, ipc, type LibraryMatch } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useCatalogPage } from "./catalog-page";
import {
  buildQuery,
  cardAction,
  cyclePick,
  firstRead,
  pageCount,
  pageWindow,
  pageWithin,
  SEARCH_DELAY_MS,
  SORTS,
  type SourcePick,
  type SourcePicks,
  visibleSources,
} from "./catalog-view";
import { CatalogNotice } from "./CatalogNotice";
import { FirstRead, FirstReadFailed } from "./FirstRead";
import { RefreshPill } from "./RefreshPill";
import { useCatalogCovers } from "./useCatalogCovers";

/** At most this many hoster links on a card without a magnet. */
const MAX_LINKS_SHOWN = 3;

/** The Oyun Kataloğu list: instant local search over what the catalog's own source and the user's JSON catalogs list. */
export function CatalogView() {
  const t = useT();
  const p = t.catalog.page;
  const sources = useCatalog((s) => s.sources);
  const tool = useCatalog((s) => s.tool);
  const loadError = useCatalog((s) => s.loadError);
  const revision = useCatalog((s) => s.revision);
  const refreshing = useCatalog((s) => s.refreshing);
  const openSettings = useUiStore((s) => s.openSettings);

  const text = useCatalogPage((s) => s.text);
  const filter = useCatalogPage((s) => s.filter);
  const { setText, change, search, goTo } = useCatalogPage.getState();
  const [items, setItems] = useState<CatalogItem[]>([]);
  /** `null` until the first page has answered: the field does not say "0 games" meanwhile. */
  const [total, setTotal] = useState<number | null>(null);
  const [loaded, setLoaded] = useState(false);
  /** Why the list could not be read; it would not be what the filters ask for. */
  const [readError, setReadError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const listTop = useRef<HTMLDivElement>(null);

  // Before its first reading the catalog's own source has nothing to filter by.
  const enabled = (sources ?? []).filter((s) => s.enabled && (tool?.ready !== false || s.id !== tool.sourceId));
  /** What the query depends on of the sources: which are on. */
  const enabledIds = enabled.map((s) => s.id).join(",");

  useEffect(() => void openCatalogTool(), []);

  // Typing pauses briefly, then the local search runs (no Enter needed).
  useEffect(() => {
    const timer = window.setTimeout(search, SEARCH_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [text, search]);

  useEffect(() => {
    let cancelled = false;
    ipc.catalog
      .query(buildQuery(filter, enabledIds === "" ? [] : enabledIds.split(",").map(Number)))
      .then((page) => {
        if (cancelled) return;
        const within = pageWithin(filter.page, page.total);
        // Fewer games than before: their last page, not an empty one.
        if (within !== filter.page) return goTo(within);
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
  }, [filter, enabledIds, revision, attempt, goTo]);

  useCatalogCovers(items, setItems, revision);

  const goToPage = (page: number) => {
    goTo(page);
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
  const first = firstRead(sources, tool);
  const own = sources.find((s) => s.id === tool?.sourceId);
  if (first === "failed" && own) return <FirstReadFailed source={own} />;
  if (first !== null) return <FirstRead step={tool?.step ?? null} />;
  if (enabled.length === 0) {
    return (
      <EmptyState className="mt-6" icon={Boxes} title={p.allOff} description={p.allOffBody}>
        <Button className="mt-5" onClick={() => openSettings("catalog")}>
          <Settings2 aria-hidden />
          {p.openSettings}
        </Button>
      </EmptyState>
    );
  }

  const pages = pageCount(total ?? 0);
  const setPicks = (picks: SourcePicks) => change({ picks });
  const allHidden = visibleSources(enabled.map((s) => s.id), filter.picks)?.length === 0;

  return (
    <>
      {/* One row at every width: the search gives way, then the refresh button's word. */}
      <div className="mt-6 flex items-center gap-2">
        <div className="relative min-w-0 flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
          <Input
            type="search"
            aria-label={p.searchLabel}
            placeholder={p.searchPlaceholder}
            value={text}
            onChange={(e) => setText(e.target.value)}
            className="pl-9 @2xl:pr-32"
          />
          <span
            aria-live="polite"
            className="pointer-events-none absolute top-1/2 right-3 hidden -translate-y-1/2 text-[12px] text-faint @2xl:block"
          >
            {total === null ? null : <Rich text={p.total} values={{ count: <span className="tabular-nums text-muted-foreground">{formatCount(total)}</span> }} />}
          </span>
        </div>
        <Select
          aria-label={p.sort}
          className="w-auto min-w-[128px] shrink-0"
          value={filter.sort}
          onValueChange={(v) => change({ sort: v as CatalogSort })}
          options={SORTS.map((s) => ({ value: s, label: p.sorts[s] }))}
        />
        {/* The loader takes the arrow's place in the same 16 px; nothing moves. */}
        <Button disabled={refreshing} aria-label={p.refresh} title={p.refresh} onClick={() => void refreshCatalog()} className="disabled:opacity-100">
          {refreshing ? <VantaLoader size={16} /> : <RefreshCw aria-hidden />}
          <span className="hidden @2xl:inline">{p.refresh}</span>
        </Button>
      </div>

      <CatalogNotice />

      {enabled.length > 1 ? (
        <SourceFilter sources={enabled} picks={filter.picks} onChange={setPicks} />
      ) : null}

      <div ref={listTop} className="scroll-mt-4" />
      {readError !== null ? (
        <ReadFailed message={readError} onRetry={readAgain} />
      ) : !loaded ? (
        <ul aria-hidden className="mt-5 grid grid-cols-2 gap-3 @[600px]:grid-cols-3 @4xl:grid-cols-4 @6xl:grid-cols-6">
          {Array.from({ length: 12 }, (_, i) => (
            <li key={i} className={cn(CARD, "p-2.5")}>
              <div className="aspect-[2/3] w-full animate-pulse rounded-[6px] bg-elevated" />
              <div className="mt-3 h-3 w-2/3 animate-pulse rounded bg-elevated" />
              <div className="mt-2 mb-1 h-3 w-1/3 animate-pulse rounded bg-elevated" />
            </li>
          ))}
        </ul>
      ) : allHidden ? (
        <EmptyState className="mt-6" icon={EyeOff} title={p.allHidden} description={p.allHiddenBody}>
          <Button className="mt-5" onClick={() => setPicks({})}>
            {p.clearPicks}
          </Button>
        </EmptyState>
      ) : items.length === 0 ? (
        <EmptyState className="mt-6" icon={Search} title={p.nothing} description={p.nothingBody} />
      ) : (
        <ul
          className={cn(
            "mt-5 grid grid-cols-2 gap-3 transition-opacity duration-300 ease-out @[600px]:grid-cols-3 @4xl:grid-cols-4 @6xl:grid-cols-6",
            refreshing && "opacity-70",
          )}
        >
          {items.map((item) => (
            <CatalogCard key={item.id} item={item} showSource={enabled.length > 1} />
          ))}
        </ul>
      )}

      {loaded && readError === null && pages > 1 ? <Pager page={filter.page} pages={pages} onGo={goToPage} /> : null}
      <RefreshPill />
    </>
  );
}

/** In place of the list: what went wrong, and another try. */
function ReadFailed({ message, onRetry }: { message: string; onRetry: () => void }) {
  const t = useT();
  return (
    <EmptyState className="mt-6" icon={CircleAlert} art="errorBlot" title={t.catalog.notices.readFailed} description={message}>
      <Button className="mt-5" onClick={onRetry}>
        <RotateCcw aria-hidden />
        {t.common.retry}
      </Button>
    </EmptyState>
  );
}

/** The three-state source chips, and in words what they leave on screen. */
function SourceFilter({ sources, picks, onChange }: { sources: CatalogSource[]; picks: SourcePicks; onChange: (picks: SourcePicks) => void }) {
  const p = useT().catalog.page;
  const named = (pick: SourcePick) => sources.filter((s) => picks[s.id] === pick).map((s) => s.name);
  const only = named("only");
  const hidden = named("hide");
  const list = (names: string[]) => (names.length > 2 ? p.sourcesOf(names.length) : names.join(", "));
  const summary = only.length > 0 ? p.showingOnly(list(only)) : hidden.length > 0 ? p.hiding(list(hidden)) : null;
  return (
    <div className="mt-2.5 flex items-center gap-3">
      <div role="group" aria-label={p.sources} className="-m-1 flex min-w-0 flex-1 gap-1.5 overflow-x-auto p-1">
        {sources.map((s) => (
          <SourceChip
            key={s.id}
            name={s.name}
            pick={picks[s.id] ?? null}
            left={only.length > 0 && picks[s.id] !== "only"}
            onClick={() => onChange(cyclePick(picks, s.id))}
          />
        ))}
      </div>
      {summary === null ? (
        <span className="hidden shrink-0 text-[12px] text-faint @4xl:block">{p.pickHint}</span>
      ) : (
        <span className="flex shrink-0 items-center gap-1 text-[12px] text-muted-foreground">
          <span role="status" className="hidden max-w-[260px] truncate @2xl:block">
            {summary}
          </span>
          <Button size="sm" variant="ghost" className="h-7 px-2 text-[12px]" onClick={() => onChange({})}>
            {p.clearPicks}
          </Button>
        </span>
      )}
    </div>
  );
}

/**
 * Nothing → only this (✓) → hidden (eye off, struck through) → nothing. The
 * mark keeps its own slot and the weight never changes, so no chip moves.
 * `left`: another source is shown alone, this one is not on screen.
 */
function SourceChip({ name, pick, left, onClick }: { name: string; pick: SourcePick | null; left: boolean; onClick: () => void }) {
  const p = useT().catalog.page;
  return (
    <button
      type="button"
      aria-label={`${name}: ${p.pickState[pick ?? "none"]}`}
      title={`${name}\n${p.pickHint}`}
      onClick={onClick}
      className={cn(
        "flex h-7 max-w-[220px] min-w-[64px] items-center gap-1.5 rounded-md border px-2 text-[12px] transition-colors duration-150 outline-none focus-visible:ring-2 focus-visible:ring-ring",
        pick === "only"
          ? "border-brand/55 bg-brand/12 text-foreground"
          : pick === "hide"
            ? "border-dashed border-hairline-strong text-faint hover:text-muted-foreground"
            : cn("border-hairline text-muted-foreground hover:border-hairline-strong hover:text-foreground", left && "text-faint"),
      )}
    >
      <span aria-hidden className="flex size-3.5 shrink-0 items-center justify-center">
        {pick === "only" ? (
          <Check className="size-3.5 text-brand" strokeWidth={2.5} />
        ) : pick === "hide" ? (
          <EyeOff className="size-3.5" />
        ) : (
          <span className="size-1 rounded-full bg-current opacity-60" />
        )}
      </span>
      <span className={cn("min-w-0 truncate", pick === "hide" && "line-through")}>{name}</span>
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
          variant={n === page ? "secondary" : "ghost"}
          aria-current={n === page ? "page" : undefined}
          aria-label={p.pageOf(n, pages)}
          onClick={() => n !== page && onGo(n)}
            // The same frame, unseen: no number gets wider when it is the current one.
            className={cn("tabular-nums min-w-9", n !== page && "border border-transparent")}
        >
          {n}
        </Button>
      ))}
      <Button size="sm" variant="ghost" disabled={page >= pages} onClick={() => onGo(page + 1)}>
        {p.next}
        <ChevronRight aria-hidden />
      </Button>
      <span className="tabular-nums ml-2 text-[12px] text-faint">{p.pageOf(page, pages)}</span>
    </nav>
  );
}

/**
 * Facts in one line with a dot between them, wrapping rather than cut: each
 * carries its dot in front, and the one at a line's start falls outside the box.
 */
const FACTS = "flex min-w-0 flex-wrap -ml-3.5 text-[12px] *:relative *:max-w-full *:truncate *:pl-3.5 *:before:absolute *:before:left-0 *:before:w-3.5 *:before:text-center *:before:content-['·']";

function CardSize({ icon: Icon, label, size }: { icon: LucideIcon; label: string; size: string }) {
  return (
    <span className="flex max-w-full items-center gap-1" title={`${label}: ${size}`}>
      <Icon aria-hidden className="size-3 shrink-0 text-faint" />
      <span className="sr-only">{label}</span>
      <span className="numeric truncate">{size}</span>
    </span>
  );
}

/** `showSource`: only with several catalogs on does the source tell cards apart. */
function CatalogCard({ item, showSource }: { item: CatalogItem; showSource: boolean }) {
  const p = useT().catalog.page;
  const [loadedSrc, setLoadedSrc] = useState<string | null>(null);
  const [broken, setBroken] = useState(false);
  const src = broken ? null : assetUrl(item.coverPath);
  const showing = src !== null && loadedSrc === src;
  // Skeleton while the lookup or the file is on its way; the title plate once we know there is none.
  const waiting = src !== null ? !showing : !item.coverChecked && !broken;
  const size = item.fileSize !== null ? formatSizeText(item.fileSize) : item.fileSizeBytes !== null ? formatBytes(item.fileSizeBytes) : null;
  const action = cardAction(item);

  const send = () => {
    ipc.catalog.download(item.id).catch((e: unknown) => notify({ tone: "error", title: getT().catalog.notices.sendFailed, message: errorMessage(e) }));
  };
  const open = (index: number) => {
    ipc.catalog.openLink(item.id, index).catch((e: unknown) => notify({ tone: "error", title: getT().catalog.notices.openFailed, message: errorMessage(e) }));
  };

  return (
    <li className={cn(CARD, "flex h-full min-w-0 flex-col p-2.5")}>
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-[6px] border border-hairline bg-elevated">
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
          <div className="@container absolute inset-0">
            <CoverPlate id={item.coverKey} title={item.cleanTitle} />
          </div>
        ) : null}
        <MatchBadge match={item.libraryMatch} />
      </div>

      <div className="flex min-w-0 flex-1 flex-col px-1 pt-2.5">
        <h2 className="line-clamp-2 text-[13px] leading-snug font-medium text-pretty text-foreground select-text" title={item.title}>
          {item.cleanTitle}
        </h2>
        <div className="mt-1 overflow-hidden">
          {item.versionHint ? (
            <p className="numeric truncate text-[12px] text-muted-foreground" title={item.versionHint}>
              {item.versionHint}
            </p>
          ) : null}
          {/* What comes down, and what it takes up in the end: a drawing each, as a card has no room for words. */}
          <p className="mt-0.5 flex flex-wrap gap-x-3 text-[12px] text-muted-foreground">
            {size === null && item.installedBytes === null ? <span className="text-faint">{p.unknownSize}</span> : null}
            {size !== null ? <CardSize icon={Download} label={p.downloadSize} size={size} /> : null}
            {item.installedBytes !== null ? <CardSize icon={HardDrive} label={p.installedSize} size={formatBytes(item.installedBytes)} /> : null}
          </p>
          {/* The date goes under the source when both do not fit, rather than cutting the source's name. */}
          <p className={cn(FACTS, "mt-0.5 text-faint")}>
            {showSource ? <span title={item.sourceName}>{item.sourceName}</span> : null}
            {item.uploadTs !== null ? <span className="tabular-nums">{dateFormat({ dateStyle: "medium" }).format(new Date(item.uploadTs * 1000))}</span> : null}
          </p>
        </div>
        <div className="mt-auto flex flex-col gap-1.5 pt-3">
          {action === "torrent" ? (
            <Button size="sm" variant="secondary" className="w-full" onClick={send}>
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
    <Badge tone="strong" size="sm" title={update ? p.updateTitle : undefined} className="absolute top-2 left-2 max-w-[calc(100%-1rem)] bg-surface/90">
      {update ? <ArrowUp className="text-brand" aria-hidden /> : <Check aria-hidden />}
      <span className="truncate">{update ? p.update : p.installed}</span>
    </Badge>
  );
}
