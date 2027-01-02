import { motion, type Variants } from "framer-motion";
import { ArrowRight, Boxes, Play, Settings2 } from "lucide-react";
import { type CSSProperties, type ReactNode, useEffect, useState } from "react";
import { useCatalog } from "@/app/catalog";
import { loadHardware, useHardware } from "@/app/hardware";
import { formatAgo, useCloud, useCloudGames } from "@/app/cloud";
import { featuredGames, formatBytes, formatLastPlayed, formatPlaytime, launchGame, useLibrary } from "@/app/library";
import { useDownloadSummary, useTorrents } from "@/app/torrents";
import { formatPercent, formatSizeText, formatSpeed, formatWholePercent } from "@/lib/format";
import { installRatio, isInstalling } from "@/lib/torrent-summary";
import { useUiStore } from "@/app/ui-store";
import { InkArt, InkWash } from "@/components/brand/InkArt";
import { CoverPlate, GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Figure } from "@/components/ui/figure";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { firstRead, startAtNewest, useCatalogCovers } from "@/features/catalog";
import { StartChoices, StoreFindDialog } from "@/features/library";
import { flyToPage, openStageOf } from "@/lib/cover-flight";
import { cleanableBytes, ensureDriveTotals, ensureGameStorage, ensureSystemScan, isCrowded, openHub, usedPercent, useSystem } from "@/features/maintenance-hub";
import { awaitedFrom } from "@/lib/stores";
import { assetUrl, type CatalogItem, type CloudGame, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { whenVisible } from "@/lib/visible-interval";
import { HardwareStrip } from "./HardwareStrip";
import { formatCount, getT, lower, useT } from "@/i18n";
import { Dot, Dotted, Rich } from "@/i18n/rich";
import { DUR, EASE_OUT } from "@/lib/motion";

const HEX = /^#[0-9a-f]{6}$/i;

/** Games on the shelf under the stage, after the one on it. */
const SHELF = 6;

// The page's single orchestrated moment: the cards settle in once per app launch.
let introPlayed = false;

const grid: Variants = { hidden: {}, show: { transition: { staggerChildren: 0.06 } } };
const cell: Variants = {
  hidden: { opacity: 0, y: 8 },
  show: { opacity: 1, y: 0, transition: { duration: DUR.slow, ease: EASE_OUT } },
};

/**
 * The game first (Step 16 D2): the last played game on a stage of its own art,
 * under it one quiet row with what may need attention, then the next games as
 * covers and the catalog.
 * The details of drives, care and backups stay on their own pages.
 */
export function OverviewPage() {
  const t = useT();
  const [playIntro] = useState(() => !introPlayed);
  useEffect(() => {
    introPlayed = true;
    // The fan service may have been started or stopped since: at every visit.
    void loadHardware();
    ensureDriveTotals();
    // These walk every game folder and the caches: not while the window waits
    // hidden in the tray (a start with Windows), only once somebody looks.
    return whenVisible(() => {
      ensureGameStorage();
      ensureSystemScan();
    });
  }, []);
  const hardware = useHardware((s) => s.state?.status.state === "running");
  // Here, not on the stage: that one changes with the first game it adds.
  const [finding, setFinding] = useState(false);

  return (
    <>
      <PageHeader title={t.shell.pages.overview} />
      <motion.div className="mt-6 grid grid-cols-12 gap-3" variants={grid} initial={playIntro ? "hidden" : false} animate="show">
        <Cell>
          <Stage onFind={() => setFinding(true)} />
        </Cell>
        <Cell>
          <QuietRow />
        </Cell>
        <CoverShelf />
        <Cell>
          <RepackLatestCard />
        </Cell>

        {/* Last, so that nothing above moves when the answer arrives. */}
        {hardware ? (
          <Cell>
            <HardwareStrip />
          </Cell>
        ) : null}
      </motion.div>
      {finding ? <StoreFindDialog onClose={() => setFinding(false)} /> : null}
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

// ── The stage: last played game ──────────────────────────────────────────

/** What the cloud module knows about one game, in a few words. */
function cloudLine(games: CloudGame[] | null, id: string, connected: boolean, lost: boolean): { text: string; tone: "ok" | "warn" | "idle" } {
  const c = getT().overview.cloud;
  if (!connected) return { text: lost ? c.connectionLost : c.disconnected, tone: "idle" };
  if (games === null) return { text: c.reading, tone: "idle" };
  const game = games.find((g) => g.gameId === id);
  if (!game || game.ignored || game.paths.length === 0) return { text: c.noLocation, tone: "idle" };
  if (game.state === "changed") return { text: c.pending, tone: "warn" };
  if (game.lastBackupAt === null) return { text: c.never, tone: "warn" };
  return { text: c.backedUp(formatAgo(game.lastBackupAt)), tone: "ok" };
}

function Stage({ onFind }: { onFind: () => void }) {
  const t = useT();
  const h = t.overview.hero;
  const games = useLibrary((s) => s.games);
  const loading = useLibrary((s) => s.load === "loading");
  const running = useLibrary((s) => s.running);
  const awaiting = useLibrary((s) => s.awaiting);
  const openGame = useUiStore((s) => s.openGame);
  const cloudGames = useCloud((s) => s.games);
  const connected = useCloud((s) => s.status?.connected ?? false);
  const lost = useCloud((s) => s.status?.connectionLost ?? false);
  useCloudGames();

  const { games: top, played } = featuredGames(games, 1);
  const game = top[0];

  if (!game) {
    return (
      <Panel className="min-h-[300px] flex-1" aria-busy={loading || undefined}>
        {/* Until the library has answered, nothing says "no games yet". */}
        <div className={cn("flex flex-1 items-center gap-8 px-7 py-7", loading && "invisible")}>
          <div className="min-w-0 flex-1">
            <h2 className="text-[20px] font-semibold tracking-[-0.01em] text-foreground">{t.library.start.title}</h2>
            <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">{t.library.start.body}</p>
            <StartChoices align="start" className="mt-6" onFind={onFind} />
          </div>
          {/* The library's own drawing; a narrow page keeps the room for the buttons. */}
          <InkArt name="library" width={260} className="mr-3 hidden shrink-0 text-faint @4xl:block" />
        </div>
      </Panel>
    );
  }

  const isRunning = game.id in running;
  const heroSrc = assetUrl(game.heroPath);
  const playtime = formatPlaytime(game.totalPlaytimeSecs);
  const cloud = cloudLine(cloudGames, game.id, connected, lost);
  const accentStyle: CSSProperties & { "--game-accent"?: string } =
    game.accentColor && HEX.test(game.accentColor) ? { "--game-accent": game.accentColor } : {};

  return (
    <Panel style={accentStyle} className="relative min-h-[300px] flex-1 overflow-hidden">
      {heroSrc ? (
        <>
          <img
            src={heroSrc}
            alt=""
            loading="eager"
            decoding="async"
            draggable={false}
            className="pointer-events-none absolute inset-0 size-full object-cover object-[center_35%]"
          />
          {/* The words stand on the page's own surface; the art shows on the right. */}
          <div aria-hidden className="pointer-events-none absolute inset-0 bg-gradient-to-r from-surface from-25% via-surface/75 via-50% to-surface/0" />
          <div aria-hidden className="pointer-events-none absolute inset-x-0 bottom-0 h-1/3 bg-gradient-to-t from-surface/80 to-transparent" />
        </>
      ) : (
        // No picture of its own: the brush wash of the game page.
        <InkWash className="absolute inset-x-[-8%] top-[4%] bottom-[-6%] text-faint ink-usu" />
      )}

      <div className="relative flex max-w-[560px] min-w-0 flex-1 flex-col justify-end gap-4 px-7 py-7">
        <div className="flex flex-wrap items-center gap-2">
          {isRunning ? <PlayingBadge game={game} /> : <Badge tone="strong">{played ? h.lastPlayed : h.featured}</Badge>}
          <span className="tabular-nums text-[12px] text-muted-foreground">{game.id in awaiting ? null : isRunning ? h.runningNow : formatLastPlayed(game.lastPlayedAt)}</span>
        </div>
        {/* Text, not the logo: most logos are white and vanish on a light theme. */}
        <h2 className="-mb-[0.1em] line-clamp-2 pb-[0.1em] text-[28px] leading-[1.1] font-semibold tracking-[-0.02em] text-foreground">{game.title}</h2>

        <dl className="flex flex-wrap gap-x-8 gap-y-2">
          <div>
            <dt className="text-[12px] text-faint">{h.totalTime}</dt>
            <dd className={cn("mt-0.5 text-[13px] text-foreground", playtime && "numeric")}>{playtime ? <Figure>{playtime}</Figure> : h.notPlayed}</dd>
          </div>
          <div className="min-w-0">
            <dt className="text-[12px] text-faint">{t.cloud.title}</dt>
            <dd className="mt-0.5 flex items-center gap-1.5 text-[13px] text-foreground">
              <StatusDot tone={cloud.tone === "ok" ? "ok" : "idle"} />
              <span className={cn("tabular-nums truncate", cloud.tone === "warn" && "text-warning")}>{cloud.text}</span>
            </dd>
          </div>
        </dl>

        <div className="flex flex-wrap items-center gap-2.5">
          {isRunning ? null : (
            <Button variant="primary" onClick={() => void launchGame(game)} className="h-10 px-5 text-[13px]">
              <Play className="fill-primary-foreground stroke-primary-foreground" />
              {t.library.play}
            </Button>
          )}
          <Button
            variant="secondary"
            onClick={() => {
              openStageOf(game.id);
              openGame(game.id);
            }}
            className="h-10"
          >
            {h.details}
            <ArrowRight />
          </Button>
        </div>
      </div>
    </Panel>
  );
}

// ── The shelf: the next games ────────────────────────────────────────────

function CoverShelf() {
  const t = useT();
  const r = t.overview.recent;
  const games = useLibrary((s) => s.games);
  const loading = useLibrary((s) => s.load === "loading");
  const running = useLibrary((s) => s.running);
  const awaiting = useLibrary((s) => s.awaiting);
  const sizes = useSystem((s) => s.games);
  const navigate = useUiStore((s) => s.navigate);
  const openGame = useUiStore((s) => s.openGame);

  const { games: top, played } = featuredGames(games, SHELF + 1);
  const rest = top.slice(1);
  // Only the stage's game, or none: nothing to put on a shelf. While the
  // library is read, the shelf keeps its room so that nothing below moves.
  if (!loading && rest.length === 0) return null;
  const total = sizes ? sizes.reduce((sum, g) => sum + (g.sizeBytes ?? 0), 0) : null;

  return (
    <Cell>
      <Panel className="flex-1" aria-busy={loading || undefined}>
        <PanelHeader
          title={played || loading ? r.played : r.added}
          aside={
            <span className="flex min-w-0 items-center gap-3">
              <span className={cn("truncate text-[12px] text-faint tabular-nums", loading && "invisible")}>
                <Rich text={r.count(formatCount(games.length), total === null ? null : "{size}")} values={{ size: total === null ? null : <span className="numeric"><Figure>{formatBytes(total)}</Figure></span> }} />
              </span>
              <Button variant="ghost" size="sm" onClick={() => navigate("library")}>
                {r.library}
                <ArrowRight />
              </Button>
            </span>
          }
        />
        {/* One row at every width: three covers where only three stand side by side. */}
        <ul className="grid grid-cols-3 gap-x-3 px-5 pt-1 pb-5 @2xl:grid-cols-6 @max-2xl:[&>li:nth-child(n+4)]:hidden">
          {loading
            ? Array.from({ length: SHELF }, (_, i) => (
                <li key={i} aria-hidden className="invisible">
                  <div className="aspect-[2/3]" />
                  <p className="mt-2 text-[13px]">&nbsp;</p>
                  <p className="mt-0.5 text-[12px]">&nbsp;</p>
                </li>
              ))
            : rest.map((game) => (
                <li key={game.id} className="group min-w-0">
                  <button
                    type="button"
                    onClick={(e) => {
                      flyToPage(game.id, e.currentTarget);
                      openGame(game.id);
                    }}
                    aria-label={t.library.details(game.title)}
                    className="relative block w-full rounded-lg outline-none transition-transform duration-200 ease-out group-hover:-translate-y-1 focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    <GameCover game={game} className="w-full rounded-lg border border-card-border" />
                    {game.id in running ? <PlayingBadge game={game} onImage className="absolute top-2 left-2 max-w-[calc(100%-1rem)]" /> : null}
                  </button>
                  <p className="mt-2 truncate text-[13px] font-medium text-foreground" title={game.title}>
                    {game.title}
                  </p>
                  <p className="tabular-nums mt-0.5 truncate text-[12px] text-muted-foreground">
                    {game.id in awaiting
                      ? t.library.awaiting(awaitedFrom(game))
                      : game.id in running
                        ? t.library.playing
                        : formatLastPlayed(game.lastPlayedAt)}
                  </p>
                </li>
              ))}
        </ul>
      </Panel>
    </Cell>
  );
}

// ── The quiet row: drives, care, backups, downloads ──────────────────────

function QuietRow() {
  const q = useT().overview.quiet;
  const navigate = useUiStore((s) => s.navigate);
  const drives = useSystem((s) => s.drives);
  const care = useSystem((s) => s.care);
  const cloudLoad = useCloud((s) => s.load);
  const cloudStatus = useCloud((s) => s.status);
  const cloudGames = useCloud((s) => s.games);
  useCloudGames();
  // Only what the row shows: a new list or install snapshot alone re-renders nothing.
  const unlisted = useTorrents((s) => s.rows === null);
  const installName = useTorrents((s) => (isInstalling(s.install) ? s.install.name : null));
  const installPercent = useTorrents((s) => (isInstalling(s.install) ? s.install.percent : null));
  const { active, speed } = useDownloadSummary();

  // The most crowded drive if one is, else the system drive.
  const crowded = drives?.filter(isCrowded) ?? [];
  const drive = crowded[0] ?? drives?.find((d) => d.isSystem) ?? drives?.[0] ?? null;
  const driveCount = drives?.length ?? 0;

  const connected = cloudStatus?.connected ?? false;
  const tracked = cloudGames?.filter((g) => !g.ignored && g.paths.length > 0) ?? null;
  const pending = tracked?.filter((g) => g.state === "changed" || g.state === "neverBackedUp").length ?? 0;

  const cloud: Pick<QuietProps, "value" | "sub" | "warn"> =
    cloudLoad === "loading"
      ? { value: null, sub: null }
      : !connected
        ? cloudStatus?.connectionLost
          ? { value: q.connectionLost, sub: q.reconnect }
          : { value: q.notConnected, sub: cloudLoad === "offline" ? q.desktopOnly : q.connect }
        : tracked === null
          ? { value: null, sub: null }
          : tracked.length === 0
            ? { value: q.connected, sub: q.noneTracked }
            : {
                value: pending > 0 ? q.pending(formatCount(pending)) : q.upToDate,
                sub: q.cloudLine(formatCount(tracked.length), formatAgo(cloudStatus?.lastSyncAt ?? null)),
                warn: pending > 0,
              };

  const ratio = installRatio({ percent: installPercent });
  const downloads: Pick<QuietProps, "value" | "sub" | "title" | "live"> = installName !== null
    ? { value: <Measured text={`{value} ${lower(q.installing)}`} value={ratio === null ? "—" : formatPercent(ratio)} />, sub: installName, title: installName, live: true }
    : unlisted
      ? { value: null, sub: null }
      : active > 0
        ? { value: <Measured text="{value}" value={formatSpeed(speed)} />, sub: q.downloading(formatCount(active)), live: true }
        : { value: q.idle, sub: q.noDownloads };

  const driveLine = (percent: string) => (drive ? q.driveLine(drive.mount.replace(/\\$/, ""), percent, driveCount) : "");
  const usedShare = drive ? formatWholePercent(usedPercent(drive)) : "";

  return (
    <Panel className="flex-1">
      <div className="grid grid-cols-2 @3xl:grid-cols-4">
        <Quiet
          term={q.drives}
          value={drive ? <Measured text={q.free("{value}")} value={formatBytes(drive.freeBytes)} warn={crowded.length > 0} /> : null}
          sub={drive ? <Rich text={driveLine("{percent}")} values={{ percent: <span className="numeric">{usedShare}</span> }} /> : null}
          title={driveLine(usedShare)}
          onOpen={() => openHub("storage")}
        />
        <Quiet term={q.care} value={care ? <Measured text="{value}" value={formatBytes(cleanableBytes(care.caches))} /> : null} sub={care ? q.cleanable : null} onOpen={() => openHub("care")} />
        <Quiet term={q.cloud} {...cloud} onOpen={() => navigate("cloud-save")} />
        <Quiet term={q.downloads} {...downloads} onOpen={() => navigate("downloads")} />
      </div>
    </Panel>
  );
}

interface QuietProps {
  term: string;
  /** `null` until it is known: the room stays, empty. */
  value: ReactNode;
  sub: ReactNode;
  /** `sub` in full, when it may be cut short. */
  title?: string;
  warn?: boolean;
  live?: boolean;
  onOpen: () => void;
}

/** A measured value at the cell's size, in mono; the words around it stay small and in the interface face. */
function Measured({ text, value, warn = false }: { text: string; value: string; warn?: boolean }) {
  return (
    <span className="text-[13px] font-normal tracking-normal text-muted-foreground">
      <Rich text={text} values={{ value: <span className={cn("numeric mr-0.5 text-[20px] font-semibold tracking-[-0.02em]", warn ? "text-warning" : "text-foreground")}><Figure unit={12}>{value}</Figure></span> }} />
    </span>
  );
}

/** One cell of the quiet row: what it is, one value, one line, and the way to its page. */
function Quiet({ term, value, sub, title, warn = false, live = false, onOpen }: QuietProps) {
  return (
    <button
      type="button"
      onClick={onOpen}
      className={cn(
        "group min-w-0 border-hairline px-5 py-4 text-left outline-none transition-colors duration-150 hover:bg-elevated focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset",
        // Two by two when narrow, one row when wide: lines only between cells.
        "[&:nth-child(even)]:border-l [&:nth-child(n+3)]:border-t @3xl:[&:nth-child(n+2)]:border-l @3xl:[&:nth-child(n+3)]:border-t-0",
      )}
    >
      <span className="flex items-center gap-2 text-[12px] text-faint">
        {live ? <span aria-hidden className="live-dot size-1.5 rounded-full bg-work-download" /> : null}
        {term}
        <ArrowRight className="ml-auto size-3.5 opacity-0 transition-opacity duration-150 group-hover:opacity-100 group-focus-visible:opacity-100" aria-hidden />
      </span>
      <span
        className={cn(
          "tabular-nums -mb-1 mt-1.5 block truncate pb-1 text-[20px] leading-none font-semibold tracking-[-0.02em]",
          warn ? "text-warning" : "text-foreground",
          value === null && "invisible",
        )}
      >
        {value ?? "–"}
      </span>
      <span className={cn("tabular-nums mt-0.5 block truncate text-[12px] text-muted-foreground", sub === null && "invisible")} title={title ?? (typeof sub === "string" ? sub : undefined)}>
        {typeof sub === "string" ? <Dotted text={sub} /> : (sub ?? "–")}
      </span>
    </button>
  );
}

// ── Latest in the catalog ────────────────────────────────────────────────

const REPACKS_SHOWN = 4;

/** The newest entries of the catalogs: a local query, plus the covers of just these. */
function RepackLatestCard() {
  const t = useT();
  const p = t.overview.repacks;
  const sources = useCatalog((s) => s.sources);
  const tool = useCatalog((s) => s.tool);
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

  // Not to where the page was left: a search there could hide what is listed here.
  const openNewest = () => {
    startAtNewest();
    navigate("catalog");
  };

  const first = sources === null ? null : firstRead(sources, tool);
  // What to do before anything can be listed.
  const setup =
    sources === null
      ? null
      : first !== null
        ? { text: first === "failed" ? t.catalog.first.failed : tool?.step ? p.preparing : p.notRead, action: p.open, icon: Boxes, run: () => navigate("catalog") }
        : sources.some((s) => s.enabled)
          ? null
          : { text: t.catalog.page.allOffBody, action: t.catalog.page.openSettings, icon: Settings2, run: () => openSettings("catalog") };

  return (
    <Panel className="flex-1">
      <PanelHeader
        title={p.title}
        // As high with its button as without.
        className="min-h-[52px]"
        aside={
          first !== null ? null : (
            <span className="flex min-w-0 items-center gap-3">
              {setup === null && total !== null && items.length > 0 ? <span className="truncate text-[12px] tabular-nums text-faint">{p.total(formatCount(total))}</span> : null}
              <Button variant="ghost" size="sm" onClick={openNewest}>
                {p.seeAll}
                <ArrowRight />
              </Button>
            </span>
          )
        }
      />
      {setup !== null ? (
        <div className="flex flex-1 flex-col items-start gap-3 px-5 pt-2 pb-5">
          <p className="text-[13px] leading-relaxed text-muted-foreground">{setup.text}</p>
          <Button size="sm" onClick={setup.run}>
            <setup.icon />
            {setup.action}
          </Button>
        </div>
      ) : total === null ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{p.reading}</p>
      ) : items.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] leading-relaxed text-muted-foreground">{p.empty}</p>
      ) : (
        <ul className="grid gap-x-3 px-3 pb-3 @3xl:grid-cols-2">
          {items.map((item) => (
            <RepackRow key={item.id} item={item} onOpen={openNewest} />
          ))}
        </ul>
      )}
    </Panel>
  );
}

/** Size and upload time; without both, the source's name. */
function repackDetails(item: CatalogItem): ReactNode {
  const size = item.fileSize !== null ? formatSizeText(item.fileSize) : item.fileSizeBytes !== null ? formatBytes(item.fileSizeBytes) : null;
  const age = item.uploadTs !== null ? formatAgo(item.uploadTs) : null;
  if (size === null) return age ?? item.sourceName;
  return (
    <>
      <span className="numeric"><Figure>{size}</Figure></span>
      {age === null ? null : (
        <>
          <Dot />
          {age}
        </>
      )}
    </>
  );
}

/** One entry: 2:3 poster, the game's name, size and age. The whole row opens the catalog. */
function RepackRow({ item, onOpen }: { item: CatalogItem; onOpen: () => void }) {
  const src = assetUrl(item.coverPath);
  const details = repackDetails(item);
  return (
    <li className="min-w-0">
      <button
        type="button"
        onClick={onOpen}
        className="flex w-full items-center gap-3 rounded-xl px-2 py-2 text-left outline-none transition-colors duration-150 hover:bg-elevated focus-visible:ring-2 focus-visible:ring-ring"
      >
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
          <span className="mt-0.5 block truncate text-[12px] text-muted-foreground tabular-nums">{details}</span>
        </span>
      </button>
    </li>
  );
}
