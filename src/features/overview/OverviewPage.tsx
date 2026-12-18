import { motion, type Variants } from "framer-motion";
import { ArrowRight, CloudUpload, Download, Gamepad2, PackageOpen, Play } from "lucide-react";
import { type CSSProperties, type ReactNode, useEffect, useState } from "react";
import { useAutomation } from "@/app/automation";
import { useCatalog } from "@/app/catalog";
import { loadHardware, useHardware } from "@/app/hardware";
import { backupAll, formatAgo, useCloud } from "@/app/cloud";
import { featuredGames, formatBytes, formatLastPlayed, formatPlaytime, launchGame, useLibrary } from "@/app/library";
import { loadServices } from "@/app/network-services";
import { formatEta, useDownloadSummary, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { isActivePhase } from "@/lib/cloud-sync";
import { formatPercent, formatSpeed } from "@/lib/format";
import { isInstalling, rowBarState, rowRatio } from "@/lib/torrent-summary";
import { useBriefly } from "@/lib/use-briefly";
import { useUiStore } from "@/app/ui-store";
import { CoverPlate, GameCover } from "@/components/game/GameCover";
import { InstallLine } from "@/components/game/InstallLine";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { DpiBadge } from "@/components/network/DpiBadge";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { ProgressBar } from "@/components/ui/progress-bar";
import { SpeedSparkline } from "@/components/ui/speed-sparkline";
import { StatusDot } from "@/components/ui/status-dot";
import { useCatalogCovers } from "@/features/catalog";
import { JobBar, SnapshotSlots } from "@/features/cloud-save";
import {
  cleanableBytes,
  DrivesSummaryCard,
  ensureGameStorage,
  ensureSystemScan,
  MaintenanceSummaryCard,
  useSystem,
} from "@/features/maintenance-hub";
import { openNetwork } from "@/features/network/network-store";
import { assetUrl, type CatalogItem, type CloudGame, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { HardwareStrip } from "./HardwareStrip";
import { formatCount, getT, useT } from "@/i18n";

const HEX = /^#[0-9a-f]{6}$/i;

// The page's single orchestrated moment: the bento settles in once per app launch.
let introPlayed = false;

const grid: Variants = { hidden: {}, show: { transition: { staggerChildren: 0.06 } } };
const cell: Variants = {
  hidden: { opacity: 0, y: 8 },
  show: { opacity: 1, y: 0, transition: { duration: 0.42, ease: [0.22, 1, 0.36, 1] } },
};

export function OverviewPage() {
  const t = useT();
  const [playIntro] = useState(() => !introPlayed);
  useEffect(() => {
    introPlayed = true;
    // The services may have been started or stopped since: at every visit.
    void loadServices();
    void loadHardware();
  }, []);
  const hardware = useHardware((s) => s.state?.status.state === "running");

  return (
    <>
      <PageHeader title={t.overview.title} description={t.overview.description} meta={<DpiBadge onOpen={() => openNetwork("dpi")} />} />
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

        {/* Last, so that nothing above moves when the answer arrives. */}
        {hardware ? (
          <Cell>
            <HardwareStrip />
          </Cell>
        ) : null}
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
  const c = getT().overview.cloud;
  if (!connected) return { text: c.disconnected, tone: "idle" };
  if (games === null) return { text: c.reading, tone: "idle" };
  const game = games.find((g) => g.gameId === id);
  if (!game || game.ignored || game.paths.length === 0) return { text: c.noLocation, tone: "idle" };
  if (game.state === "changed") return { text: c.pending, tone: "warn" };
  if (game.lastBackupAt === null) return { text: c.never, tone: "warn" };
  return { text: c.backedUp(formatAgo(game.lastBackupAt)), tone: "ok" };
}

function LastPlayedHero() {
  const t = useT();
  const h = t.overview.hero;
  const games = useLibrary((s) => s.games);
  const loading = useLibrary((s) => s.load === "loading");
  const running = useLibrary((s) => s.running);
  const openGame = useUiStore((s) => s.openGame);
  const navigate = useUiStore((s) => s.navigate);
  const cloudGames = useCloud((s) => s.games);
  const connected = useCloud((s) => s.status?.connected ?? false);

  const { games: top, played } = featuredGames(games, 1);
  const game = top[0];

  if (!game) {
    return (
      <Panel className="flex-1" aria-busy={loading || undefined}>
        {/* Until the library has answered, nothing says "no games yet". */}
        <div className={cn("flex flex-1 flex-wrap items-center gap-8 px-6 py-6", loading && "invisible")}>
          <EmptyCovers />
          <div className="min-w-0 max-w-[44ch]">
            <h2 className="text-[20px] font-semibold tracking-[-0.01em] text-foreground">{h.emptyTitle}</h2>
            <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">
              {h.emptyBody}
            </p>
            <Button size="sm" className="mt-4" onClick={() => navigate("library")}>
              <Gamepad2 />
              {h.openLibrary}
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
          aria-label={t.library.details(game.title)}
          className="shrink-0 overflow-hidden rounded-xl border border-card-border outline-none transition-transform duration-200 hover:-translate-y-0.5 focus-visible:ring-2 focus-visible:ring-ring"
        >
          <GameCover game={game} eager className="w-[96px] @2xl:w-[116px]" />
        </button>

        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            {isRunning ? <PlayingBadge /> : <Badge tone="strong">{played ? h.lastPlayed : h.featured}</Badge>}
            <span className="numeric text-[12px] text-muted-foreground">{isRunning ? h.runningNow : formatLastPlayed(game.lastPlayedAt)}</span>
          </div>
          <h2 className="mt-2 truncate text-[28px] font-semibold tracking-[-0.02em] text-foreground">{game.title}</h2>

          <dl className="mt-3 flex flex-wrap gap-x-8 gap-y-2">
            <div>
              <dt className="text-[12px] text-faint">{h.totalTime}</dt>
              <dd className="numeric mt-0.5 text-[13px] text-foreground">{playtime ?? h.notPlayed}</dd>
            </div>
            <div className="min-w-0">
              <dt className="text-[12px] text-faint">{t.cloud.title}</dt>
              <dd className="mt-0.5 flex items-center gap-1.5 text-[13px] text-foreground">
                <StatusDot tone={cloud.tone === "ok" ? "ok" : "idle"} />
                <span className={cn("numeric truncate", cloud.tone === "warn" && "text-warning")}>{cloud.text}</span>
              </dd>
            </div>
          </dl>

          <div className="mt-4 flex flex-wrap items-center gap-2.5">
            {isRunning ? null : (
              <Button variant="primary" onClick={() => void launchGame(game)} className="h-10 px-5 text-[13px]">
                <Play className="fill-primary-foreground stroke-primary-foreground" />
                {t.library.play}
              </Button>
            )}
            <Button variant="secondary" onClick={() => openGame(game.id)} className="h-10">
              {h.details}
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
  const t = useT();
  const a = t.overview.activity;
  const rows = useTorrents((s) => s.rows);
  const history = useTorrents((s) => s.history);
  const navigate = useUiStore((s) => s.navigate);
  const { active, speed } = useDownloadSummary();
  const install = useTorrents((s) => (isInstalling(s.install) ? s.install : null));
  const live = rows?.filter((r) => r.status === "downloading" || r.status === "checking") ?? [];

  useEffect(() => {
    ensureGameStorage();
    ensureSystemScan();
  }, []);

  if (live.length === 0 && install === null) return <SummaryCard />;

  const shown = live.slice(0, install ? 1 : 2);

  return (
    <Panel className="flex-1">
      <PanelHeader
        title={a.title}
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <span aria-hidden className={cn("live-dot size-2 rounded-full", active > 0 ? "bg-work-download" : "bg-work-install")} />
            {active > 0 ? <span className="numeric text-foreground">{formatSpeed(speed)}</span> : a.installing}
          </span>
        }
      />
      {/* Spoken when something starts or ends; the numbers below change every second. */}
      <p role="status" className="sr-only">
        {a.status(active, install?.name ?? null)}
      </p>
      {active > 0 ? <SpeedSparkline className="mx-5 mt-2" samples={history} height={44} label={a.sparkline(formatSpeed(speed))} /> : null}
      <ul className="flex flex-col gap-4 px-5 pt-4 pb-4">
        {install ? (
          <li className="min-w-0">
            <p className="mb-1.5 flex min-w-0 items-center gap-2 text-[13px] font-medium text-foreground" title={install.name}>
              <PackageOpen className="size-4 shrink-0 text-work-install" aria-label={a.installing} />
              <span className="truncate">{install.name}</span>
            </p>
            <InstallLine install={install} />
          </li>
        ) : null}
        {shown.map((r) => {
          return (
            <li key={r.id} className="min-w-0">
              <p className="flex min-w-0 items-center gap-2 text-[13px] font-medium text-foreground" title={r.name}>
                <Download className={cn("size-4 shrink-0", r.status === "downloading" ? "text-work-download" : "text-muted-foreground")} aria-hidden />
                <span className="truncate">{r.name}</span>
              </p>
              <ProgressBar className="mt-1.5" label={a.progress(r.name)} value={rowRatio(r)} state={rowBarState(r)} work="download" />
              <p className="numeric mt-1.5 flex gap-3 text-[12px] text-muted-foreground">
                <span className="min-w-[6ch] text-foreground">{formatPercent(rowRatio(r) ?? 0)}</span>
                <span className="min-w-[12ch]">{r.status === "checking" ? t.torrent.status.checking : formatSpeed(r.downloadSpeed)}</span>
                {r.etaSecs !== null ? <span>{t.torrent.eta.left(formatEta(r.etaSecs))}</span> : null}
              </p>
            </li>
          );
        })}
        {live.length > shown.length ? <p className="text-[12px] text-faint">{a.more(live.length - shown.length)}</p> : null}
      </ul>
      <div className="mt-auto border-t border-hairline px-5 py-3">
        <Button size="sm" variant="secondary" onClick={() => navigate("downloads")}>
          <Download />
          {a.goDownloads}
          <ArrowRight />
        </Button>
      </div>
    </Panel>
  );
}

/** With nothing downloading: four numbers about the library, the disk and the rules. */
function SummaryCard() {
  const s = useT().overview.summary;
  const games = useLibrary((s) => s.games);
  const loading = useLibrary((s) => s.load === "loading");
  const sizes = useSystem((s) => s.games);
  const care = useSystem((s) => s.care);
  const rules = useAutomation((s) => s.rules);
  const navigate = useUiStore((s) => s.navigate);

  const totalBytes = sizes ? sizes.reduce((sum, g) => sum + (g.sizeBytes ?? 0), 0) : null;
  const active = rules?.filter((r) => r.enabled).length;

  return (
    <Panel className="flex-1">
      <PanelHeader
        title={s.title}
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="idle" />
            {s.noDownloads}
          </span>
        }
      />
      <dl className="grid flex-1 grid-cols-2 content-center gap-x-6 gap-y-5 px-5 pt-3 pb-5">
        <Kpi term={s.games} value={loading ? "…" : String(games.length)} />
        <Kpi term={s.totalSize} value={totalBytes === null ? "…" : formatBytes(totalBytes)} />
        <Kpi term={s.cleanable} value={care ? formatBytes(cleanableBytes(care.caches)) : "…"} />
        <Kpi term={s.activeRules} value={active === undefined ? "…" : String(active)} />
      </dl>
      <div className="mt-auto border-t border-hairline px-5 py-3">
        <Button size="sm" variant="ghost" onClick={() => navigate("downloads")}>
          {s.downloads}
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
      <dd className="numeric mt-1 truncate text-[20px] leading-none font-semibold tracking-[-0.02em] text-foreground">{value}</dd>
    </div>
  );
}

// ── Recent games ──────────────────────────────────────────────────────────

function RecentGamesCard() {
  const r = useT().overview.recent;
  const games = useLibrary((s) => s.games);
  const loading = useLibrary((s) => s.load === "loading");
  const running = useLibrary((s) => s.running);
  const navigate = useUiStore((s) => s.navigate);
  const openGame = useUiStore((s) => s.openGame);

  const featured = featuredGames(games, 4);

  return (
    <Panel className="flex-1">
      <PanelHeader
        title={featured.played || games.length === 0 ? r.played : r.added}
        aside={
          <Button variant="ghost" size="sm" onClick={() => navigate("library")}>
            {r.library}
            <ArrowRight />
          </Button>
        }
      />
      {games.length === 0 ? (
        <p className={cn("px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground", loading && "invisible")}>{r.empty}</p>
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
  const t = useT();
  const playtime = formatPlaytime(game.totalPlaytimeSecs);
  return (
    <li className="group flex items-center gap-3 rounded-xl px-2 py-2 hover:bg-elevated">
      <button type="button" onClick={onOpen} className="flex min-w-0 flex-1 items-center gap-3 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <GameCover game={game} className="w-10 shrink-0 rounded-sm border border-hairline" />
        <span className="min-w-0">
          <span className="block truncate text-[13px] font-medium text-foreground">{game.title}</span>
          <span className="mt-0.5 block truncate text-[12px] text-muted-foreground">
            {running ? <span className="text-brand">{t.library.playing}</span> : <span className="numeric">{formatLastPlayed(game.lastPlayedAt)}</span>}
            {playtime ? (
              <>
                <span className="text-faint">{t.overview.recent.totalPrefix}</span>
                <span className="numeric">{playtime}</span>
              </>
            ) : null}
          </span>
        </span>
      </button>
      {running ? (
        <span aria-hidden className="live-dot mr-3 size-2 rounded-full bg-brand" />
      ) : (
        <Button
          size="sm"
          variant="ghost"
          aria-label={t.library.playTitle(game.title)}
          onClick={() => void launchGame(game)}
          className="opacity-70 group-hover:opacity-100 focus-visible:opacity-100"
        >
          <Play fill="currentColor" />
          {t.library.play}
        </Button>
      )}
    </li>
  );
}

// ── Latest in the catalog ────────────────────────────────────────────────────────

const REPACKS_SHOWN = 4;

/** The newest entries of the JSON catalogs: a local query, plus the covers of just these. */
function RepackLatestCard() {
  const t = useT();
  const p = t.overview.repacks;
  const sources = useCatalog((s) => s.sources);
  const revision = useCatalog((s) => s.revision);
  const navigate = useUiStore((s) => s.navigate);
  const openSettings = useUiStore((s) => s.openSettings);
  const [items, setItems] = useState<CatalogItem[]>([]);
  // `null` until the first answer.
  const [total, setTotal] = useState<number | null>(null);

  useEffect(() => {
    let cancelled = false;
    ipc.catalog
      .query({ query: "", sourceIds: null, sort: "newest", page: 1, limit: REPACKS_SHOWN })
      .then((page) => {
        if (cancelled) return;
        setItems(page.items);
        setTotal(page.total);
      })
      .catch(() => {
        if (!cancelled) setTotal((current) => current ?? 0);
      });
    return () => {
      cancelled = true;
    };
  }, [revision]);

  useCatalogCovers(items, setItems, revision);

  // What to do in Settings before anything can be listed.
  const setup =
    sources === null
      ? null
      : sources.length === 0
        ? { text: p.noSources, action: p.addSource }
        : sources.some((s) => s.enabled)
          ? null
          : { text: t.catalog.page.allOffBody, action: t.catalog.page.openSettings };

  return (
    <Panel className="flex-1">
      <PanelHeader
        title={p.title}
        aside={
          <Button variant="ghost" size="sm" onClick={() => navigate("catalog")}>
            {p.seeAll}
            <ArrowRight />
          </Button>
        }
      />
      {setup !== null ? (
        <div className="flex flex-1 flex-col items-start gap-3 px-5 pt-2 pb-5">
          <p className="text-[13px] leading-relaxed text-muted-foreground">{setup.text}</p>
          <Button size="sm" onClick={() => openSettings("catalog")}>
            {setup.action}
          </Button>
        </div>
      ) : total === null ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{p.reading}</p>
      ) : items.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">{p.empty}</p>
      ) : (
        <div className="flex flex-1 flex-col px-3 pb-3">
          <ul className="flex flex-col">
            {items.map((item) => (
              <RepackRow key={item.id} item={item} onOpen={() => navigate("catalog")} />
            ))}
          </ul>
          <p className="numeric mt-auto px-2 pt-3 text-[12px] text-faint">{p.total(formatCount(total))}</p>
        </div>
      )}
    </Panel>
  );
}

/** Size and upload time; without both, the source's name. */
function repackDetails(item: CatalogItem): string {
  const size = item.fileSize ?? (item.fileSizeBytes !== null ? formatBytes(item.fileSizeBytes) : null);
  const age = item.uploadTs !== null ? formatAgo(item.uploadTs) : null;
  return [size, age].filter((x) => x !== null).join(" · ") || item.sourceName;
}

/** One entry: 2:3 poster, the game's name, size and age, and an open button. */
function RepackRow({ item, onOpen }: { item: CatalogItem; onOpen: () => void }) {
  const src = assetUrl(item.coverPath);
  const details = repackDetails(item);
  const p = useT().overview.repacks;
  return (
    <li className="group flex items-center gap-3 rounded-xl px-2 py-2 hover:bg-elevated">
      <button type="button" onClick={onOpen} className="flex min-w-0 flex-1 items-center gap-3 rounded-sm text-left outline-none focus-visible:ring-2 focus-visible:ring-ring">
        <span className="relative block aspect-[2/3] w-10 shrink-0 overflow-hidden rounded-sm border border-hairline bg-elevated">
          {src ? (
            <img src={src} alt="" width={80} height={120} loading="lazy" decoding="async" draggable={false} className="absolute inset-0 size-full object-cover" />
          ) : (
            <span className="@container absolute inset-0">
              <CoverPlate id={item.coverKey} title={item.cleanTitle} />
            </span>
          )}
        </span>
        <span className="min-w-0">
          <span className="line-clamp-2 text-[13px] leading-snug font-medium text-foreground" title={item.title}>
            {item.cleanTitle}
          </span>
          <span className="numeric mt-0.5 block truncate text-[12px] text-muted-foreground">
            {details}
          </span>
        </span>
      </button>
      <Button size="icon" variant="ghost" aria-label={p.openIn(item.cleanTitle)} title={p.open} onClick={onOpen} className="opacity-70 group-hover:opacity-100 focus-visible:opacity-100">
        <ArrowRight aria-hidden />
      </Button>
    </li>
  );
}

// ── Cloud Save ────────────────────────────────────────────────────────────

function CloudSaveCard() {
  const c = useT().overview.cloudCard;
  const load = useCloud((s) => s.load);
  const status = useCloud((s) => s.status);
  const navigate = useUiStore((s) => s.navigate);

  if (load !== "ready" || !status?.connected) {
    return (
      <Panel className="flex-1">
        <PanelHeader
          title={c.title}
          aside={
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone="idle" />
              {load === "loading" ? null : load === "offline" ? c.desktopOnly : c.notConnected}
            </span>
          }
        />
        <p className="px-5 pt-2 text-[13px] leading-relaxed text-muted-foreground">
          {c.body}
        </p>
        <div className="mt-auto flex items-center gap-3 px-5 pt-4 pb-5">
          <Button size="sm" disabled={load !== "ready"} onClick={() => navigate("cloud-save")}>
            <CloudUpload />
            {c.connect}
          </Button>
        </div>
      </Panel>
    );
  }
  return <ConnectedCloudCard keep={status.settings.keepCount} lastSyncAt={status.lastSyncAt} email={status.accountEmail} />;
}

function ConnectedCloudCard({ keep, lastSyncAt, email }: { keep: number; lastSyncAt: number | null; email: string | null }) {
  const t = useT();
  const c = t.overview.cloudCard;
  const games = useCloud((s) => s.games);
  const jobs = useCloud((s) => s.jobs);
  const navigate = useUiStore((s) => s.navigate);
  const [backingUp, setBackingUp] = useState(false);
  const [backedUp, showBackedUp] = useBriefly();

  // Until the list is read, 0 and "no backups yet" would be guesses: their room stays, empty.
  const reading = games === null;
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
        title={c.title}
        aside={
          <span className="flex min-w-0 items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="ok" />
            <span className="truncate">{email ?? c.connected}</span>
          </span>
        }
      />
      {/* Top-aligned like the neighbouring cards: the totals first, then what happened last. */}
      <div className="flex flex-1 flex-col gap-4 px-5 pt-2 pb-4">
        <dl className="grid grid-cols-3 gap-x-4 border-b border-hairline pb-3">
          <Spec term={c.tracked} value={<span className={cn("numeric", reading && "invisible")}>{tracked.length}</span>} />
          <Spec term={c.pending} value={<span className={cn("numeric", pending > 0 && "text-warning", reading && "invisible")}>{pending}</span>} />
          <Spec term={c.lastSync} value={<span className="numeric">{formatAgo(lastSyncAt)}</span>} />
        </dl>
        {active ? (
          <div aria-live="polite">
            <p className="truncate text-[13px] text-foreground">
              {t.cloud.phases[active.phase]}: <span className="font-medium">{active.title}</span>
            </p>
            <JobBar job={active} className="mt-2" />
          </div>
        ) : latest ? (
          <ul aria-label={c.recentBackups} className="flex flex-col gap-2.5">
            {recent.map((g) => (
              <li key={g.gameId} className="flex items-center gap-3">
                <StatusDot tone={g.state === "changed" ? "idle" : "ok"} />
                <span className="min-w-0 flex-1 truncate text-[13px] text-foreground" title={g.title}>
                  {g.title}
                </span>
                {g.state === "changed" ? <span className="shrink-0 text-[12px] text-warning">{c.newSave}</span> : null}
                <SnapshotSlots count={g.snapshotCount} keep={keep} />
                <span className="numeric w-24 shrink-0 text-right text-[12px] text-muted-foreground">{formatAgo(g.lastBackupAt)}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className={cn("text-[13px] text-muted-foreground", reading && "invisible")}>{c.empty}</p>
        )}
      </div>
      <div className="mt-auto flex items-center gap-2 border-t border-hairline px-5 py-3">
        <Button
          size="sm"
          disabled={backingUp || active !== undefined || tracked.length === 0}
          onClick={() => {
            setBackingUp(true);
            void backupAll().then((ok) => {
              setBackingUp(false);
              if (ok) showBackedUp();
            });
          }}
        >
          {backingUp || backedUp ? <VantaLoader tone="mono" done={!backingUp} /> : <CloudUpload />}
          {c.backupAll}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => navigate("cloud-save")}>
          {t.cloud.title}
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
