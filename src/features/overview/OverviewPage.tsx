import { motion, type Variants } from "framer-motion";
import { ArrowRight, Check, CloudUpload, Command, Cpu, Gamepad2, LoaderCircle, Play } from "lucide-react";
import { type CSSProperties, type ReactNode, useEffect, useState } from "react";
import { backupAll, formatAgo, isActivePhase, PHASE_COPY, useCloud } from "@/app/cloud";
import { describeGlobalShortcut, openDataDir, useCoreStatus, PALETTE_GLOBAL_KEYS } from "@/app/core-status";
import { featuredGames, formatLastPlayed, formatPlaytime, launchGame, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { KeyCombo } from "@/components/ui/kbd";
import { PageHeader } from "@/components/ui/page-header";
import { PathActions } from "@/components/ui/path-actions";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { ProgressBar, SnapshotSlots } from "@/features/cloud-save";
import { MaintenanceSummaryCard } from "@/features/maintenance-hub";
import { assetUrl, type CloudGame, type Game, ipc } from "@/lib/tauri";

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
      <PageHeader
        title="Genel bakış"
        description="Vanta Deck'in durumu ve hızlı eylemler. Oyunlarını ekledikçe bu sayfa dolacak."
      />
      <motion.div
        className="mt-7 grid grid-cols-12 gap-3"
        variants={grid}
        initial={playIntro ? "hidden" : false}
        animate="show"
      >
        <LastPlayedHero />
        <motion.div variants={cell} className="col-span-12 flex @4xl:col-span-7">
          <RecentGamesCard />
        </motion.div>
        <motion.div variants={cell} className="col-span-12 flex @2xl:col-span-6 @4xl:col-span-5">
          <CloudSaveCard />
        </motion.div>
        <motion.div variants={cell} className="col-span-12 flex @2xl:col-span-6 @4xl:col-span-5">
          <ControlsCard />
        </motion.div>
        <motion.div variants={cell} className="col-span-12 flex @4xl:col-span-7">
          <CoreCard />
        </motion.div>
        <motion.div variants={cell} className="col-span-12 flex">
          <MaintenanceSummaryCard />
        </motion.div>
      </motion.div>
    </>
  );
}

// ── Last played wide hero ─────────────────────────────────────────────────

function LastPlayedHero() {
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const openGame = useUiStore((s) => s.openGame);

  if (games.length === 0) return null;

  const { games: top, played } = featuredGames(games, 1);
  const game = top[0];
  if (!game) return null;

  const isRunning = game.id in running;
  const heroSrc = assetUrl(game.heroPath);
  const playtime = formatPlaytime(game.totalPlaytimeSecs);
  const accentStyle: CSSProperties & { "--game-accent"?: string } =
    game.accentColor && HEX.test(game.accentColor) ? { "--game-accent": game.accentColor } : {};

  return (
    <motion.div variants={cell} className="col-span-12 flex">
      <Panel style={accentStyle} className="relative flex-1 overflow-hidden">
        <div aria-hidden className="game-glow pointer-events-none absolute inset-0" />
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
            <div
              aria-hidden
              className="pointer-events-none absolute inset-0 bg-gradient-to-r from-surface via-surface/85 to-surface/40"
            />
          </>
        ) : null}

        <div className="relative flex flex-wrap items-center gap-5 px-6 py-5">
          <button
            type="button"
            onClick={() => openGame(game.id)}
            aria-label={`${game.title} ayrıntıları`}
            className="shrink-0 overflow-hidden rounded-xl border border-hairline-strong outline-none transition-transform duration-200 hover:-translate-y-0.5 focus-visible:ring-2 focus-visible:ring-ring"
          >
            <GameCover game={game} eager className="w-[74px] @2xl:w-[86px]" />
          </button>

          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              {isRunning ? (
                <PlayingBadge />
              ) : (
                <Badge tone="next">{played ? "Son oynanan" : "Öne çıkan"}</Badge>
              )}
              <span className="numeric text-[12px] text-muted-foreground">
                {isRunning ? "Şu an çalışıyor" : formatLastPlayed(game.lastPlayedAt)}
              </span>
              {playtime ? (
                <span className="text-[12px] text-faint">
                  · Toplam <span className="numeric text-muted-foreground">{playtime}</span>
                </span>
              ) : null}
            </div>
            <h2 className="mt-1.5 truncate text-[20px] font-semibold tracking-[-0.02em] text-foreground @2xl:text-[22px]">
              {game.title}
            </h2>
            <div className="mt-3.5 flex flex-wrap items-center gap-2.5">
              {isRunning ? null : (
                <Button variant="primary" size="sm" onClick={() => void launchGame(game)}>
                  <Play fill="currentColor" />
                  Kaldığın yerden oyna
                </Button>
              )}
              <Button variant="secondary" size="sm" onClick={() => openGame(game.id)}>
                Ayrıntılar
                <ArrowRight />
              </Button>
            </div>
          </div>
        </div>
      </Panel>
    </motion.div>
  );
}

// ── Recent games ──────────────────────────────────────────────────────────

const coverStack = (
  <div aria-hidden className="relative h-[136px] w-[156px] shrink-0">
    <div className="absolute top-3 left-2 h-[112px] w-[76px] -rotate-[9deg] rounded-[10px] border border-dashed border-hairline-strong" />
    <div className="absolute top-3 right-2 h-[112px] w-[76px] rotate-[9deg] rounded-[10px] border border-dashed border-hairline-strong" />
    <div className="absolute top-1 left-1/2 grid h-[120px] w-[80px] -translate-x-1/2 place-items-center rounded-[10px] border border-hairline bg-elevated">
      <Gamepad2 className="size-6 text-faint" strokeWidth={1.5} />
    </div>
  </div>
);

function RecentGamesCard() {
  const games = useLibrary((s) => s.games);
  if (games.length === 0) return <EmptyRecentGames />;

  const featured = featuredGames(games, 4);
  return <RecentGamesList games={featured.games} heading={featured.played ? "Son oynananlar" : "Son eklenenler"} />;
}

function RecentGamesList({ games, heading }: { games: Game[]; heading: string }) {
  const navigate = useUiStore((s) => s.navigate);
  const openGame = useUiStore((s) => s.openGame);
  const running = useLibrary((s) => s.running);

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={Gamepad2}
        title={heading}
        aside={
          <Button variant="ghost" size="sm" onClick={() => navigate("library")}>
            Kütüphane
            <ArrowRight />
          </Button>
        }
      />
      <ul className="flex flex-col px-3 pb-3">
        {games.map((game) => {
          const playtime = formatPlaytime(game.totalPlaytimeSecs);
          const isRunning = game.id in running;
          return (
            <li key={game.id} className="group flex items-center gap-3 rounded-xl px-2 py-2 hover:bg-elevated">
              <button
                type="button"
                onClick={() => openGame(game.id)}
                className="flex min-w-0 flex-1 items-center gap-3 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                <GameCover game={game} className="w-10 shrink-0 rounded-md border border-hairline" />
                <span className="min-w-0">
                  <span className="block truncate text-[13px] font-medium text-foreground">{game.title}</span>
                  <span className="mt-0.5 block truncate text-[12px] text-muted-foreground">
                    {isRunning ? (
                      <span className="text-brand-alt">Oynanıyor</span>
                    ) : (
                      <span className="numeric">{formatLastPlayed(game.lastPlayedAt)}</span>
                    )}
                    {playtime ? (
                      <>
                        <span className="text-faint">, toplam </span>
                        <span className="numeric">{playtime}</span>
                      </>
                    ) : null}
                  </span>
                </span>
              </button>
              {isRunning ? (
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
        })}
      </ul>
    </Panel>
  );
}

function EmptyRecentGames() {
  const navigate = useUiStore((s) => s.navigate);
  return (
    <Panel className="flex-1">
      <PanelHeader icon={Gamepad2} title="Son oynananlar" />
      <div className="flex flex-1 items-center gap-8 px-6 pt-2 pb-6">
        {coverStack}
        <div className="min-w-0 max-w-[40ch]">
          <h3 className="text-[16px] font-medium tracking-[-0.01em] text-foreground">Kütüphanen henüz boş</h3>
          <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">
            Bir oyun klasörü eklediğinde son oynadıkların ve oynama sürelerin burada, tek tıkla başlatılabilir halde
            görünür.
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
          title="Google Drive yedekleme"
          aside={
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone="idle" />
              {load === "offline" ? "Masaüstünde çalışır" : "Bağlı değil"}
            </span>
          }
        />
        <p className="px-5 pt-2 text-[13px] leading-relaxed text-muted-foreground">
          Oyun kapanınca kayıtların zstd ile sıkıştırılıp kendi Google Drive'ına yüklenir; her yükleme SHA-256 ile
          doğrulanır ve oyun başına son sürümler saklanır.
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
  const latest = tracked.reduce<CloudGame | null>(
    (best, g) => (g.lastBackupAt !== null && (best?.lastBackupAt ?? 0) < g.lastBackupAt ? g : best),
    null,
  );

  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={CloudUpload}
        title="Google Drive yedekleme"
        aside={
          <span className="flex min-w-0 items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="ok" />
            <span className="truncate">{email ?? "Bağlı"}</span>
          </span>
        }
      />
      <div className="flex flex-col gap-4 px-5 pt-3 pb-4">
        {active ? (
          <div aria-live="polite">
            <p className="truncate text-[13px] text-foreground">
              {PHASE_COPY[active.phase]}: <span className="font-medium">{active.title}</span>
            </p>
            <ProgressBar value={active.progress} className="mt-2" />
          </div>
        ) : latest ? (
          <div className="flex items-center gap-3">
            <SnapshotSlots count={latest.snapshotCount} keep={keep} />
            <p className="min-w-0 truncate text-[13px] text-muted-foreground">
              <span className="text-foreground">{latest.title}</span>,{" "}
              <span className="numeric">{formatAgo(latest.lastBackupAt)}</span>
            </p>
          </div>
        ) : (
          <p className="text-[13px] text-muted-foreground">Henüz yedek yok. Kayıt konumu bilinen oyunları tek seferde yedekleyebilirsin.</p>
        )}
        <dl className="grid grid-cols-3 gap-x-6">
          <Spec term="Takip edilen" value={<span className="numeric">{tracked.length}</span>} />
          <Spec term="Yedek bekleyen" value={<span className="numeric">{pending}</span>} />
          <Spec term="Son eşitleme" value={<span className="numeric">{formatAgo(lastSyncAt)}</span>} />
        </dl>
      </div>
      <div className="mt-auto flex items-center gap-2 border-t border-hairline px-5 py-3.5">
        <Button
          size="sm"
          variant="primary"
          disabled={backingUp || active !== undefined || tracked.length === 0}
          onClick={() => {
            setBackingUp(true);
            void backupAll().finally(() => setBackingUp(false));
          }}
        >
          {backingUp ? <LoaderCircle className="animate-spin" aria-hidden /> : <CloudUpload />}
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
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="mt-1 text-[13px] text-foreground">{value}</dd>
    </div>
  );
}

// ── Command & tray controls ───────────────────────────────────────────────

function ControlsCard() {
  const setPaletteOpen = useUiStore((s) => s.setPaletteOpen);
  const snapshot = useCoreStatus((s) => s.snapshot);
  const shortcut = describeGlobalShortcut(snapshot);

  return (
    <Panel className="flex-1">
      <PanelHeader icon={Command} title="Komut ve tepsi" />
      <ul className="flex flex-col px-5 pb-2">
        <ControlRow
          title="Komut paleti"
          description="Sayfalara ve pencere eylemlerine klavyeden ulaş."
          control={
            <Button size="sm" onClick={() => setPaletteOpen(true)}>
              Aç
              <KeyCombo keys={["Ctrl", "K"]} />
            </Button>
          }
        />
        <ControlRow
          title="Mini widget"
          description="Tepsi panelini ekranın sağ altında aç."
          control={
            <Button
              size="sm"
              onClick={() => {
                ipc.toggleTrayWidget().catch((err: unknown) => console.error("toggle widget failed", err));
              }}
            >
              Göster
            </Button>
          }
        />
        <ControlRow
          title="Global kısayol"
          description={shortcut.description}
          control={
            <span className="flex flex-col items-end gap-1.5">
              <KeyCombo keys={PALETTE_GLOBAL_KEYS} />
              <span className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
                <StatusDot tone={shortcut.tone} />
                {shortcut.label}
              </span>
            </span>
          }
        />
      </ul>
    </Panel>
  );
}

function ControlRow({ title, description, control }: { title: string; description: string; control: ReactNode }) {
  return (
    <li className="flex items-center gap-4 border-b border-hairline py-3.5 last:border-b-0">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{title}</p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{description}</p>
      </div>
      {control}
    </li>
  );
}

// ── Core & roadmap ────────────────────────────────────────────────────────

type RoadmapStatus = "done" | "next" | "planned";

const ROADMAP: ReadonlyArray<{ phase: number; items: ReadonlyArray<{ label: string; status: RoadmapStatus }> }> = [
  {
    phase: 1,
    items: [
      { label: "Uygulama kabuğu", status: "done" },
      { label: "Komut paleti", status: "done" },
      { label: "Sistem tepsisi", status: "done" },
      { label: "Oyun kütüphanesi", status: "done" },
      { label: "Cloud Save", status: "done" },
      { label: "Repack oyunlar", status: "done" },
      { label: "Torrent", status: "done" },
    ],
  },
  {
    phase: 2,
    items: [
      { label: "Depolama analizi", status: "done" },
      { label: "Bakım merkezi", status: "done" },
      { label: "Otomasyon", status: "done" },
    ],
  },
  {
    phase: 3,
    items: [
      { label: "Windows servisi", status: "next" },
      { label: "DPI ve DNS", status: "planned" },
      { label: "Fan kontrolü", status: "planned" },
    ],
  },
];

function CoreCard() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const ready = snapshot.state === "ready" ? snapshot : null;
  const placeholder = snapshot.state === "loading" ? "…" : "—";

  return (
    <Panel className="flex-1">
      <PanelHeader icon={Cpu} title="Çekirdek ve yol haritası" />
      <dl className="grid grid-cols-[auto_auto_minmax(0,1fr)] gap-x-8 px-5 pt-3 pb-4">
        <Stat term="Sürüm">{ready ? `v${ready.info.version}` : placeholder}</Stat>
        <Stat term="Event bus">
          {ready ? (
            <>
              {ready.core.eventBus.subscribers}
              <span className="font-sans text-muted-foreground"> abone, kapasite </span>
              {ready.core.eventBus.capacity}
            </>
          ) : (
            placeholder
          )}
        </Stat>
        <Stat term="Veri klasörü">
          {ready ? (
            <PathActions path={ready.info.dataDir} onOpen={openDataDir} />
          ) : snapshot.state === "offline" ? (
            "Masaüstü uygulamasında görünür"
          ) : (
            placeholder
          )}
        </Stat>
      </dl>
      <div className="mt-auto flex flex-col gap-3 border-t border-hairline px-5 py-4">
        {ROADMAP.map((row) => (
          <div key={row.phase} className="flex items-start gap-4">
            <span className="w-11 shrink-0 pt-[3px] text-[12px] text-faint">Faz {row.phase}</span>
            <ul className="flex flex-wrap gap-1.5">
              {row.items.map((item) => (
                <li key={item.label}>
                  <Badge tone={item.status}>
                    {item.status === "done" ? <Check aria-hidden /> : null}
                    {item.label}
                    {item.status === "next" ? <span className="text-faint">sırada</span> : null}
                  </Badge>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
    </Panel>
  );
}

function Stat({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[13px] text-foreground">
        {children}
      </dd>
    </div>
  );
}
