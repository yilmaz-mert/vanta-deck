import { CheckCheck, ExternalLink, Newspaper, RefreshCw, Settings as SettingsIcon } from "lucide-react";
import { useEffect, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { refreshFeeds, useFeeds } from "@/app/feeds";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Select } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Segmented } from "@/components/ui/segmented";
import { Switch } from "@/components/ui/switch";
import { assetUrl, errorMessage, type FeedItem, type FeedScope, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const PAGE_SIZE = 30;

const SCOPES: Record<FeedScope, string> = {
  all: "Tümü",
  library: "Kütüphanemdeki oyunlar",
  keywords: "Anahtar kelimelerim",
};

export function FeedsPage() {
  const feeds = useFeeds((s) => s.feeds);
  const revision = useFeeds((s) => s.revision);
  const refreshing = useFeeds((s) => s.refreshing);
  const openSettings = useUiStore((s) => s.openSettings);

  const [scope, setScope] = useState<FeedScope>("all");
  const [unreadOnly, setUnreadOnly] = useState(false);
  const [feedId, setFeedId] = useState<number | null>(null);
  const [count, setCount] = useState(PAGE_SIZE);

  // The chosen source may have been removed in Settings meanwhile.
  useEffect(() => {
    if (feeds && feedId !== null && !feeds.some((f) => f.id === feedId)) setFeedId(null);
  }, [feeds, feedId]);
  const [items, setItems] = useState<FeedItem[]>([]);
  const [total, setTotal] = useState(0);
  const [loaded, setLoaded] = useState(false);

  // One request carries every item shown so far, so a refresh keeps the list in place.
  useEffect(() => {
    let cancelled = false;
    ipc.feeds
      .items({ scope, unreadOnly, feedId, offset: 0, limit: count })
      .then((page) => {
        if (cancelled) return;
        setItems(page.items);
        setTotal(page.total);
        setLoaded(true);
      })
      .catch((e: unknown) => {
        if (!cancelled) notify({ tone: "error", title: "Haberler okunamadı", message: errorMessage(e) });
      });
    return () => {
      cancelled = true;
    };
  }, [scope, unreadOnly, feedId, count, revision]);

  const changeFilter = <T,>(set: (value: T) => void) => (value: T) => {
    set(value);
    setCount(PAGE_SIZE);
  };

  const noSources = feeds !== null && feeds.length === 0;
  const unread = feeds?.reduce((n, f) => n + f.unreadCount, 0) ?? 0;

  return (
    <div className="mx-auto max-w-[920px]">
      <PageHeader
        title="Haberler"
        description="Eklediğin RSS, Atom ve JSON Feed kaynakları; kütüphanendeki oyunlarla ve anahtar kelimelerinle eşleşenler öne çıkar."
        actions={
          <>
            <Button size="sm" variant="ghost" disabled={unread === 0} onClick={() => void ipc.feeds.markAllRead(feedId).catch(() => {})}>
              <CheckCheck />
              Hepsini okundu say
            </Button>
            <Button size="sm" disabled={refreshing || noSources} onClick={() => void refreshFeeds()}>
              <RefreshCw className={cn(refreshing && "animate-spin")} aria-hidden />
              Yenile
            </Button>
          </>
        }
      />

      {noSources ? (
        <EmptyState
          className="mt-7"
          icon={Newspaper}
          title="Henüz haber kaynağı yok"
          description="Takip etmek istediğin sitenin RSS, Atom ya da JSON Feed adresini ekle; haberler burada toplanır."
        >
          <Button className="mt-5" onClick={() => openSettings("feeds")}>
            <SettingsIcon />
            Kaynak ekle
          </Button>
        </EmptyState>
      ) : (
        <>
          <div className="mt-6 flex flex-wrap items-center gap-x-4 gap-y-3">
            <Segmented label="Haber kapsamı" options={SCOPES} value={scope} onChange={changeFilter(setScope)} />
            <Select
              aria-label="Kaynak"
              className="w-auto max-w-[240px]"
              value={feedId ?? ""}
              onChange={(e) => changeFilter(setFeedId)(e.target.value === "" ? null : Number(e.target.value))}
            >
              <option value="">Tüm kaynaklar</option>
              {feeds?.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.title}
                </option>
              ))}
            </Select>
            <label className="flex cursor-pointer items-center gap-2 text-[13px] text-muted-foreground">
              <Switch checked={unreadOnly} onCheckedChange={changeFilter(setUnreadOnly)} aria-label="Yalnızca okunmamışlar" />
              Yalnız okunmamış
            </label>
          </div>

          {loaded && items.length === 0 ? (
            <EmptyState
              className="mt-6"
              icon={Newspaper}
              title="Gösterilecek haber yok"
              description={scope === "all" && !unreadOnly ? "Kaynaklar henüz haber vermedi; Yenile'yi dene." : "Bu süzgece uyan haber yok."}
            />
          ) : (
            <ul className="mt-5 flex flex-col gap-3">
              {items.map((item) => (
                <ItemCard key={item.id} item={item} />
              ))}
            </ul>
          )}

          {items.length < total ? (
            <div className="mt-5 flex justify-center">
              <Button onClick={() => setCount((c) => c + PAGE_SIZE)}>Daha fazla ({total - items.length})</Button>
            </div>
          ) : null}
        </>
      )}
    </div>
  );
}

function ItemCard({ item }: { item: FeedItem }) {
  const [broken, setBroken] = useState(false);
  const image = broken ? null : assetUrl(item.imagePath);
  const open = () => {
    ipc.feeds.openItem(item.id).catch((e: unknown) => notify({ tone: "error", title: "Sayfa açılamadı", message: errorMessage(e) }));
  };

  return (
    <li className="flex gap-4 rounded-[14px] border border-hairline bg-surface p-4">
      {image ? (
        <img
          src={image}
          alt=""
          loading="lazy"
          onError={() => setBroken(true)}
          className="hidden aspect-video w-[168px] shrink-0 self-start rounded-lg border border-hairline bg-elevated object-cover @xl:block"
        />
      ) : null}
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-center gap-x-2 text-[12px] text-faint">
          {item.read ? null : <span aria-label="Okunmadı" className="size-2 shrink-0 rounded-full bg-brand" />}
          <span className="truncate text-muted-foreground">{item.feedTitle}</span>
          {item.publishedAt !== null ? <span className="numeric">{formatAgo(item.publishedAt)}</span> : null}
        </p>
        <h2 className={cn("mt-1 text-[15px] leading-snug font-medium text-pretty select-text", item.read ? "text-muted-foreground" : "text-foreground")}>
          {item.title}
        </h2>
        {item.summary ? <p className="mt-1.5 line-clamp-3 text-[13px] leading-relaxed text-muted-foreground select-text">{item.summary}</p> : null}
        <div className="mt-3 flex flex-wrap items-center gap-2">
          {item.matches.map((m) => (
            <span key={m} className="rounded-md border border-brand/30 bg-brand/10 px-2 py-0.5 text-[12px] text-foreground">
              {m}
            </span>
          ))}
          {item.hasLink ? (
            <Button size="sm" variant="ghost" className="-ml-2" onClick={open}>
              <ExternalLink aria-hidden />
              Kaynağa git
            </Button>
          ) : null}
        </div>
      </div>
    </li>
  );
}
