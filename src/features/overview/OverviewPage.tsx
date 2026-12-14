import { motion, type Variants } from "framer-motion";
import { ArrowRight, CloudUpload, Download, Gamepad2, Newspaper, Play, Activity } from "lucide-react";
import { type CSSProperties, type ReactNode, useEffect, useState } from "react";
import { useAutomation } from "@/app/automation";
import { backupAll, formatAgo, isActivePhase, PHASE_COPY, useCloud } from "@/app/cloud";
import { useFeeds } from "@/app/feeds";
import { featuredGames, formatBytes, formatLastPlayed, formatPlaytime, launchGame, useLibrary } from "@/app/library";
import { formatEta, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { formatSpeed } from "@/lib/format";
import { useUiStore } from "@/app/ui-store";
import { GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { SpeedSparkline } from "@/components/ui/speed-sparkline";
import { StatusDot } from "@/components/ui/status-dot";
import { ProgressBar, SnapshotSlots } from "@/features/cloud-save";
import {
  cleanableBytes,
  DrivesSummaryCard,
  ensureGameStorage,
  ensureSystemScan,
  MaintenanceSummaryCard,
  useSystem,
} from "@/features/maintenance-hub";
import { assetUrl, type CloudGame, type FeedItem, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const HEX = /^#[0-9a-f]{6}$/i;

// The page's single orchestrated moment: the bento settles in once per app launch.
let introPlayed = false;

const grid: Variants = { hidden: {}, show: { transition: { staggerChildren: 0.06 } } };
const cell: Variants = {
  hidden: { opacity: 0, y: 8 },
  show: { opacity: 1, y: 0, transition: { duration: 0.42, ease: [0.22, 1, 0.36, 1] } },
};

export function OverviewPage() {
  const [playIntro] = useState(() => !introPlayed);
  useEffect(() => {
    introPlayed = true;
  }, []);

  return (
    <>
      <PageHeader title="Genel bakış" description="Oyunların, indirmelerin, yedeklerin ve sistemin tek bakışta." />
      <motion.div className="mt-6 grid grid-cols-12 gap-3" variants={grid} initial={playIntro ? "hidden" : false} animate="show">
        {/* Top row: last played hero + live activity */}
        <Cell className="@4xl:col-span-8">
          <LastPlayedHero />
        </Cell>
        <Cell className="@4xl:col-span-4">
          <ActivityCard />
        </Cell>

        {/* Middle row: three equal cards */}
        <Cell className="@3xl:col-span-6 @5xl:col-span-4">
          <RecentGamesCard />
        </Cell>
        <Cell className="@3xl:col-span-6 @5xl:col-span-4">
          <RepackLatestCard />
        </Cell>
        <Cell className="@3xl:col-span-12 @5xl:col-span-4">
          <CloudSaveCard />
        </Cell>

        {/* Bottom row: drives + maintenance */}
        <Cell className="@4xl:col-span-6">
          <DrivesSummaryCard />
        </Cell>
        <Cell className="@4xl:col-span-6">
          <MaintenanceSummaryCard />
        </Cell>
      </motion.div>
    </>
  );
}

function Cell({ className, children }: { className?: string; children: ReactNode }) {
  return (
    <motion.div variants={cell} className={cn("col-span-12 flex min-w-0", className)}>
      {children}
    </motion.div>
  );
}

// ── Last played hero ──────────────────────────────────────────────────────

/** What the cloud module knows about one game, in a few words. */
function cloudLine(games: CloudGame[] | null, id: string, connected: boolean): { text: string; tone: "ok" | "warn" | "idle" } {
  if (!connected) return { text: "Google Drive bağlı değil", tone: "idle" };
  if (games === null) return { text: "Okunuyor…", tone: "idle" };
  const game = games.find((g) => g.gameId === id);
  if (!game || game.ignored || game.paths.length === 0) return { text: "Kayıt konumu yok", tone: "idle" };
  if (game.state === "changed") return { text: "Yeni kayıt, yedek bekliyor", tone: "warn" };
  if (game.lastBackupAt === null) return { text: "Henüz yedeklenmedi", tone: "warn" };
  return { text: `Yedekli, ${formatAgo(game.lastBackupAt)}`, tone: "ok" };
}

function LastPlayedHero() {
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const openGame = useUiStore((s) => s.openGame);
  const navigate = useUiStore((s) => s.navigate);
  const cloudGames = useCloud((s) => s.games);
  const connected = useCloud((s) => s.status?.connected ?? false);

  const { games: top, played } = featuredGames(games, 1);
  const game = top[0];

  if (!game) {
    return (
      <Panel className="flex-1">
        <div className="flex flex-1 flex-wrap items-center gap-8 px-6 py-6">
          <EmptyCovers />
          <div className="min-w-0 max-w-[44ch]">
            <h2 className="text-[18px] font-semibold tracking-[-0.01em] text-foreground">Kütüphanen henüz boş</h2>
            <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">
              Bir oyun klasörü eklediğinde son oynadığın oyun burada, oynama süresi ve yedek durumuyla birlikte tek tıkla başlatılabilir halde görünür.
            </p>
            <Button size="sm" className="mt-4" onClick={() => navigate("library")}>
              <Gamepad2 />
              Kütüphaneyi aç
            </Button>
          </div>
        </div>
      </Panel>
    );
  }

  const isRunning = game.id in running;
  const heroSrc = assetUrl(game.heroPath);
  const playtime = formatPlaytime(game.totalPlaytimeSecs);
  const cloud = cloudLine(cloudGames, game.id, connected);
  const accentStyle: CSSProperties & { "--game-accent"?: string } =
    game.accentColor && HEX.test(game.accentColor) ? { "--game-accent": game.accentColor } : {};

  return (
    <Panel style={accentStyle} className="relative flex-1 overflow-hidden">
      {heroSrc ? (
        <>
          <img
            src={heroSrc}
            alt=""
            loading="eager"
            decoding="async"
            draggable={false}
            className="pointer-events-none absolute inset-0 size-full object-cover opacity-22"
          />
          <div aria-hidden className="pointer-events-none absolute inset-0 bg-gradient-to-r from-surface via-surface/85 to-surface/40" />
        </>
      ) : null}

      <div className="relative flex flex-1 flex-wrap items-center gap-6 px-6 py-6">
        <button
          type="button"
          onClick={() => openGame(game.id)}
          aria-label={`${game.title} ayrıntıları`}
          className="shrink-0 overflow-hidden rounded-xl border border-card-border outline-none transition-transform duration-200 hover:-translate-y-0.5 focus-visible:ring-2 focus-visible:ring-ring"
        >
          <GameCover game={game} eager className="w-[96px] @2xl:w-[116px]" />
        </button>

        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            {isRunning ? <PlayingBadge /> : <Badge tone="next">{played ? "Son oynanan" : "Öne çıkan"}</Badge>}
            <span className="numeric text-[12px] text-muted-foreground">{isRunning ? "Şu an çalışıyor" : formatLastPlayed(game.lastPlayedAt)}</span>
          </div>
          <h2 className="mt-2 truncate text-[24px] font-semibold tracking-[-0.02em] text-foreground @2xl:text-[28px]">{game.title}</h2>

          <dl className="mt-3 flex flex-wrap gap-x-8 gap-y-2">
            <div>
              <dt className="text-[12px] text-faint">Toplam süre</dt>
              <dd className="numeric mt-0.5 text-[13px] text-foreground">{playtime ?? "Henüz oynanmadı"}</dd>
            </div>
            <div className="min-w-0">
              <dt className="text-[12px] text-faint">Cloud Save</dt>
              <dd className="mt-0.5 flex items-center gap-1.5 text-[13px] text-foreground">
                <StatusDot tone={cloud.tone === "ok" ? "ok" : "idle"} />
                <span className={cn("numeric truncate", cloud.tone === "warn" && "text-warning")}>{cloud.text}</span>
              </dd>
            </div>
          </dl>

          <div className="mt-4 flex flex-wrap items-center gap-2.5">
            {isRunning ? null : (
              <Button variant="primary" onClick={() => void launchGame(game)} className="h-10 px-5 text-[14px]">
                <Play className="fill-primary-foreground stroke-primary-foreground" />
                Oyna
              </Button>
            )}
            <Button variant="secondary" onClick={() => openGame(game.id)} className="h-10">
              Ayrıntılar
              <ArrowRight />
            </Button>
          </div>
        </div>
      </div>
    </Panel>
  );
}

const EmptyCovers = () => (
  <div aria-hidden className="relative h-[136px] w-[156px] shrink-0">
    <div className="absolute top-3 left-2 h-[112px] w-[76px] -rotate-[9deg] rounded-[10px] border border-dashed border-hairline-strong" />
    <div className="absolute top-3 right-2 h-[112px] w-[76px] rotate-[9deg] rounded-[10px] border border-dashed border-hairline-strong" />
    <div className="absolute top-1 left-1/2 grid h-[120px] w-[80px] -translate-x-1/2 place-items-center rounded-[10px] border border-hairline bg-elevated">
      <Gamepad2 className="size-6 text-faint" strokeWidth={1.5} />
    </div>
  </div>
);

// ── Live activity & summary ───────────────────────────────────────────────

function ActivityCard() {
  const rows = useTorrents((s) => s.rows);
  const history = useTorrents((s) => s.history);
  const navigate = useUiStore((s) => s.navigate);
  const live = rows?.filter((r) => r.status === "downloading" || r.status === "checking") ?? [];

  useEffect(() => {
    ensureGameStorage();
    ensureSystemScan();
  }, []);

  if (live.length === 0) return <SummaryCard />;

  const speed = live.reduce((sum, r) => sum + r.downloadSpeed, 0);
  const shown = live.slice(0, 2);

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={Activity}
        title="Canlı aktivite"
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <span aria-hidden className="live-dot size-2 rounded-full bg-brand-alt" />
            <span className="numeric text-foreground">{formatSpeed(speed)}</span>
          </span>
        }
      />
      <SpeedSparkline className="mx-5 mt-2" samples={history} height={44} label={`Son 60 saniyenin indirme hızı, şu an ${formatSpeed(speed)}`} />
      <ul className="flex flex-col gap-4 px-5 pt-4 pb-4" aria-live="polite">
        {shown.map((r) => {
          const ratio = r.totalBytes > 0 ? Math.min(1, r.progressBytes / r.totalBytes) : 0;
          return (
            <li key={r.id} className="min-w-0">
              <p className="truncate text-[13px] font-medium text-foreground" title={r.name}>
                {r.name}
              </p>
              <div className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-elevated" role="progressbar" aria-label={`${r.name} ilerlemesi`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.floor(ratio * 100)}>
                <div className="h-full origin-left rounded-full bg-brand transition-transform duration-700 ease-out" style={{ transform: `scaleX(${ratio})` }} />
              </div>
              <p className="numeric mt-1.5 flex gap-3 text-[12px] text-muted-foreground">
                <span className="text-foreground">%{Math.floor(ratio * 100)}</span>
                <span>{formatSpeed(r.downloadSpeed)}</span>
                {r.etaSecs !== null ? <span>{formatEta(r.etaSecs)} kaldı</span> : null}
              </p>
            </li>
          );
        })}
        {live.length > shown.length ? <p className="text-[12px] text-faint">+{live.length - shown.length} indirme daha</p> : null}
      </ul>
      <div className="mt-auto border-t border-hairline px-5 py-3">
        <Button size="sm" variant="secondary" onClick={() => navigate("downloads")}>
          <Download />
          İndirmeler'e git
          <ArrowRight />
        </Button>
      </div>
    </Panel>
  );
}

/** With nothing downloading: four numbers about the library, the disk and the rules. */
function SummaryCard() {
  const games = useLibrary((s) => s.games);
  const sizes = useSystem((s) => s.games);
  const care = useSystem((s) => s.care);
  const rules = useAutomation((s) => s.rules);
  const navigate = useUiStore((s) => s.navigate);

  const totalBytes = sizes ? sizes.reduce((sum, g) => sum + (g.sizeBytes ?? 0), 0) : null;
  const active = rules?.filter((r) => r.enabled).length;

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={Activity}
        title="Özet"
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="idle" />
            İndirme yok
          </span>
        }
      />
      <dl className="grid flex-1 grid-cols-2 content-center gap-x-6 gap-y-5 px-5 pt-3 pb-5">
        <Kpi term="Oyun sayısı" value={String(games.length)} />
        <Kpi term="Toplam boyut" value={totalBytes === null ? "…" : formatBytes(totalBytes)} />
        <Kpi term="Temizlenebilir alan" value={care ? formatBytes(cleanableBytes(care.caches)) : "…"} />
        <Kpi term="Aktif kural" value={active === undefined ? "…" : String(active)} />
      </dl>
      <div className="mt-auto border-t border-hairline px-5 py-3">
        <Button size="sm" variant="ghost" onClick={() => navigate("downloads")}>
          İndirmeler
          <ArrowRight />
        </Button>
      </div>
    </Panel>
  );
}

function Kpi({ term, value }: { term: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[24px] leading-none font-semibold tracking-[-0.02em] text-foreground">{value}</dd>
    </div>
  );
}

// ── Recent games ──────────────────────────────────────────────────────────

function RecentGamesCard() {
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const navigate = useUiStore((s) => s.navigate);
  const openGame = useUiStore((s) => s.openGame);

  const featured = featuredGames(games, 4);

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={Gamepad2}
        title={featured.played || games.length === 0 ? "Son oynananlar" : "Son eklenenler"}
        aside={
          <Button variant="ghost" size="sm" onClick={() => navigate("library")}>
            Kütüphane
            <ArrowRight />
          </Button>
        }
      />
      {games.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">Oyun eklediğinde burada, tek tıkla başlatılabilir halde görünür.</p>
      ) : (
        <ul className="flex flex-col px-3 pb-3">
          {featured.games.map((game) => (
            <RecentGameRow key={game.id} game={game} running={game.id in running} onOpen={() => openGame(game.id)} />
          ))}
        </ul>
      )}
    </Panel>
  );
}

function RecentGameRow({ game, running, onOpen }: { game: Game; running: boolean; onOpen: () => void }) {
  const playtime = formatPlaytime(game.totalPlaytimeSecs);
  return (
    <li className="group flex items-center gap-3 rounded-xl px-2 py-2 hover:bg-elevated">
      <button type="button" onClick={onOpen} className="flex min-w-0 flex-1 items-center gap-3 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <GameCover game={game} className="w-10 shrink-0 rounded-md border border-hairline" />
        <span className="min-w-0">
          <span className="block truncate text-[13px] font-medium text-foreground">{game.title}</span>
          <span className="mt-0.5 block truncate text-[12px] text-muted-foreground">
            {running ? <span className="text-brand-alt">Oynanıyor</span> : <span className="numeric">{formatLastPlayed(game.lastPlayedAt)}</span>}
            {playtime ? (
              <>
                <span className="text-faint">, toplam </span>
                <span className="numeric">{playtime}</span>
              </>
            ) : null}
          </span>
        </span>
      </button>
      {running ? (
        <span aria-hidden className="live-dot mr-3 size-2 rounded-full bg-brand-alt" />
      ) : (
        <Button
          size="sm"
          variant="ghost"
          aria-label={`${game.title} oyna`}
          onClick={() => void launchGame(game)}
          className="opacity-70 group-hover:opacity-100 focus-visible:opacity-100"
        >
          <Play fill="currentColor" />
          Oyna
        </Button>
      )}
    </li>
  );
}

// ── Latest repacks ────────────────────────────────────────────────────────

const REPACKS_SHOWN = 4;

/** The newest downloadable releases of the local feed (nothing is fetched from the network here). */
function RepackLatestCard() {
  const feeds = useFeeds((s) => s.feeds);
  const revision = useFeeds((s) => s.revision);
  const navigate = useUiStore((s) => s.navigate);
  const openSettings = useUiStore((s) => s.openSettings);
  const [page, setPage] = useState<{ items: FeedItem[]; total: number } | null>(null);

  useEffect(() => {
    let cancelled = false;
    ipc.feeds
      .items({ feedId: null, query: "", downloadableOnly: true, showHidden: false, offset: 0, limit: REPACKS_SHOWN })
      .then((p) => {
        if (!cancelled) setPage({ items: p.items, total: p.total });
      })
      .catch(() => {
        if (!cancelled) setPage((current) => current ?? { items: [], total: 0 });
      });
    return () => {
      cancelled = true;
    };
  }, [revision]);

  const noSources = feeds !== null && feeds.length === 0;

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={Newspaper}
        title="Repack Oyunlar'dan son düşenler"
        aside={
          <Button variant="ghost" size="sm" onClick={() => navigate("feeds")}>
            Tümünü gör
            <ArrowRight />
          </Button>
        }
      />
      {noSources ? (
        <div className="flex flex-1 flex-col items-start gap-3 px-5 pt-2 pb-5">
          <p className="text-[13px] leading-relaxed text-muted-foreground">Henüz haber kaynağı yok. Bir RSS adresi eklediğinde son sürümler burada görünür.</p>
          <Button size="sm" onClick={() => openSettings("feeds")}>
            Kaynak ekle
          </Button>
        </div>
      ) : page === null ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">Okunuyor…</p>
      ) : page.items.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">İndirilebilir sürüm yok. Kaynaklar yenilendiğinde burada listelenir.</p>
      ) : (
        <div className="flex flex-1 flex-col px-3 pb-3">
          <ul className="flex flex-col">
            {page.items.map((item) => (
              <RepackRow key={item.id} item={item} onOpen={() => navigate("feeds")} />
            ))}
          </ul>
          <p className="numeric mt-auto px-2 pt-3 text-[12px] text-faint">{page.total.toLocaleString("tr")} indirilebilir sürüm</p>
        </div>
      )}
    </Panel>
  );
}

/** `Boyut · Tür` from the item's own meta; without a genre the publish time, without both the source name. */
function repackDetails(item: FeedItem): string {
  const meta = (key: string) => item.meta.find((m) => m.key === key)?.value.trim() || null;
  const size = item.downloadBytes !== null ? formatBytes(item.downloadBytes) : meta("Boyut");
  const kind = meta("Tür") ?? (item.publishedAt !== null ? formatAgo(item.publishedAt) : null);
  return [size, kind].filter((x) => x !== null).join(" · ") || item.feedTitle;
}

/** One release: 2:3 poster, the whole title, size and kind, and an open button. */
function RepackRow({ item, onOpen }: { item: FeedItem; onOpen: () => void }) {
  const src = assetUrl(item.imagePath);
  const details = repackDetails(item);
  return (
    <li className="group flex items-center gap-3 rounded-xl px-2 py-2 hover:bg-elevated">
      <button type="button" onClick={onOpen} className="flex min-w-0 flex-1 items-center gap-3 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <span className="relative block aspect-[2/3] w-10 shrink-0 overflow-hidden rounded-md border border-hairline bg-elevated">
          {src ? (
            <img src={src} alt="" width={80} height={120} loading="lazy" decoding="async" draggable={false} className="absolute inset-0 size-full object-cover" />
          ) : (
            <Newspaper className="absolute top-1/2 left-1/2 size-4 -translate-x-1/2 -translate-y-1/2 text-faint" strokeWidth={1.5} aria-hidden />
          )}
        </span>
        <span className="min-w-0">
          <span className="line-clamp-2 text-[13px] leading-snug font-medium text-foreground" title={item.title}>
            {item.title}
          </span>
          <span className="numeric mt-0.5 block truncate text-[12px] text-muted-foreground">
            {details}
          </span>
        </span>
      </button>
      <Button size="icon" variant="ghost" aria-label={`${item.title}, Repack Oyunlar'da aç`} title="Aç" onClick={onOpen} className="opacity-70 group-hover:opacity-100 focus-visible:opacity-100">
        <ArrowRight aria-hidden />
      </Button>
    </li>
  );
}

// ── Cloud Save ────────────────────────────────────────────────────────────

function CloudSaveCard() {
  const load = useCloud((s) => s.load);
  const status = useCloud((s) => s.status);
  const navigate = useUiStore((s) => s.navigate);

  if (load !== "ready" || !status?.connected) {
    return (
      <Panel className="flex-1">
        <PanelHeader
          icon={CloudUpload}
          title="Google Drive Cloud Save"
          aside={
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone="idle" />
              {load === "offline" ? "Masaüstünde çalışır" : "Bağlı değil"}
            </span>
          }
        />
        <p className="px-5 pt-2 text-[13px] leading-relaxed text-muted-foreground">
          Oyun kapanınca kayıtların zstd ile sıkıştırılıp kendi Google Drive'ına yüklenir; her yükleme SHA-256 ile doğrulanır ve oyun başına son sürümler saklanır.
        </p>
        <div className="mt-auto flex items-center gap-3 px-5 pt-4 pb-5">
          <Button size="sm" disabled={load !== "ready"} onClick={() => navigate("cloud-save")}>
            <CloudUpload />
            Google Drive'ı bağla
          </Button>
        </div>
      </Panel>
    );
  }
  return <ConnectedCloudCard keep={status.settings.keepCount} lastSyncAt={status.lastSyncAt} email={status.accountEmail} />;
}

function ConnectedCloudCard({ keep, lastSyncAt, email }: { keep: number; lastSyncAt: number | null; email: string | null }) {
  const games = useCloud((s) => s.games);
  const jobs = useCloud((s) => s.jobs);
  const navigate = useUiStore((s) => s.navigate);
  const [backingUp, setBackingUp] = useState(false);

  const tracked = (games ?? []).filter((g) => !g.ignored && g.paths.length > 0);
  const pending = tracked.filter((g) => g.state === "changed" || g.state === "neverBackedUp").length;
  const active = Object.values(jobs).find((j) => isActivePhase(j.phase));
  const recent = tracked
    .filter((g) => g.lastBackupAt !== null)
    .sort((a, b) => (b.lastBackupAt ?? 0) - (a.lastBackupAt ?? 0))
    .slice(0, 3);
  const latest = recent[0] ?? null;

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={CloudUpload}
        title="Google Drive Cloud Save"
        aside={
          <span className="flex min-w-0 items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="ok" />
            <span className="truncate">{email ?? "Bağlı"}</span>
          </span>
        }
      />
      {/* Top-aligned like the neighbouring cards: the totals first, then what happened last. */}
      <div className="flex flex-1 flex-col gap-4 px-5 pt-2 pb-4">
        <dl className="grid grid-cols-3 gap-x-4 border-b border-hairline pb-3">
          <Spec term="Takip edilen" value={<span className="numeric">{tracked.length}</span>} />
          <Spec term="Yedek bekleyen" value={<span className={cn("numeric", pending > 0 && "text-warning")}>{pending}</span>} />
          <Spec term="Son eşitleme" value={<span className="numeric">{formatAgo(lastSyncAt)}</span>} />
        </dl>
        {active ? (
          <div aria-live="polite">
            <p className="truncate text-[13px] text-foreground">
              {PHASE_COPY[active.phase]}: <span className="font-medium">{active.title}</span>
            </p>
            <ProgressBar value={active.progress} className="mt-2" />
          </div>
        ) : latest ? (
          <ul aria-label="Son yedekler" className="flex flex-col gap-2.5">
            {recent.map((g) => (
              <li key={g.gameId} className="flex items-center gap-3">
                <StatusDot tone={g.state === "changed" ? "idle" : "ok"} />
                <span className="min-w-0 flex-1 truncate text-[13px] text-foreground" title={g.title}>
                  {g.title}
                </span>
                {g.state === "changed" ? <span className="shrink-0 text-[12px] text-warning">Yeni kayıt</span> : null}
                <SnapshotSlots count={g.snapshotCount} keep={keep} />
                <span className="numeric w-24 shrink-0 text-right text-[12px] text-muted-foreground">{formatAgo(g.lastBackupAt)}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-[13px] text-muted-foreground">Henüz yedek yok. Kayıt konumu bilinen oyunları tek seferde yedekleyebilirsin.</p>
        )}
      </div>
      <div className="mt-auto flex items-center gap-2 border-t border-hairline px-5 py-3">
        <Button
          size="sm"
          variant="primary"
          disabled={backingUp || active !== undefined || tracked.length === 0}
          onClick={() => {
            setBackingUp(true);
            void backupAll().finally(() => setBackingUp(false));
          }}
        >
          {backingUp ? <VantaLoader tone="mono" /> : <CloudUpload />}
          Tümünü yedekle
        </Button>
        <Button size="sm" variant="ghost" onClick={() => navigate("cloud-save")}>
          Cloud Save
          <ArrowRight />
        </Button>
      </div>
    </Panel>
  );
}

function Spec({ term, value }: { term: string; value: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="truncate text-[12px] text-faint">{term}</dt>
      <dd className="mt-1 truncate text-[13px] text-foreground">{value}</dd>
    </div>
  );
}
