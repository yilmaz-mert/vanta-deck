import { AppWindow, ArrowDown, ArrowRight, CloudUpload, Download, Maximize2, PackageOpen, Pause, Play, Power } from "lucide-react";
import { type ReactNode, useEffect, useLayoutEffect, useState } from "react";
import { backupAll, ensureCloudStatus, formatAgo, useCloud } from "@/app/cloud";
import { ensureCoreStatus, useCoreStatus } from "@/app/core-status";
import { ensureLibrary, featuredGames, formatLastPlayed, launchGame, useLibrary } from "@/app/library";
import { ensureGameMode, loadGameMode, useGameMode } from "@/app/game-mode";
import { loadServices } from "@/app/network-services";
import { useNotices } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { isActivePhase } from "@/lib/cloud-sync";
import { formatSpeed } from "@/lib/format";
import { GameCover } from "@/components/game/GameCover";
import { InstallLine } from "@/components/game/InstallLine";
import { SessionClock } from "@/components/game/SessionClock";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { DpiBadge } from "@/components/network/DpiBadge";
import { GameModePill } from "@/features/game-mode/GameModePill";
import { NoticeStack } from "@/components/ui/notice-stack";
import { LogoMark } from "@/components/brand/LogoMark";
import { Button } from "@/components/ui/button";
import { ProgressBar } from "@/components/ui/progress-bar";
import { StatusDot } from "@/components/ui/status-dot";
import { errorMessage, type InstallProgress, ipc } from "@/lib/tauri";
import { rowBarState, rowRatio } from "@/lib/torrent-summary";
import { type TorrentStatus, useTorrentStatus } from "./useTorrentStatus";
import { cn } from "@/lib/utils";
import { useT } from "@/i18n";

function openMain() {
  ipc.showMainWindow().catch((err: unknown) => console.error("show main failed", err));
}

function openDownloads() {
  ipc.showMainWindow("downloads").catch((err: unknown) => console.error("show downloads failed", err));
}

function quit() {
  ipc.quitApp().catch((err: unknown) => console.error("quit failed", err));
}

/** 360×470 Windows 11–style flyout. Fixed layout: never scrolls. Hides on blur (Rust) or Esc. */
export function TrayWidget() {
  const t = useT();
  const w = t.tray;
  const snapshot = useCoreStatus((s) => s.snapshot);
  const running = snapshot.state === "ready";
  // Only which cards stand, not the numbers: those change every second, in `DownloadsArea` alone.
  const [cards, setCards] = useState<DownloadCards>(NO_CARDS);
  // The flyout never scrolls: each card takes the room of a game row.
  const gameRows = 3 - (cards.downloads ? 1 : 0) - (cards.install ? 1 : 0);
  const gamesLoaded = useLibrary((s) => s.load !== "loading");
  const cloudLoaded = useCloud((s) => s.load !== "loading");
  const gameModeRead = useGameMode((s) => s.read);
  const complete = snapshot.state !== "loading" && gamesLoaded && cloudLoaded && cards.loaded && gameModeRead;

  // Rust builds the window hidden and shows it once everything stands: no empty card, nothing that moves.
  useEffect(() => {
    if (!complete) return;
    const frame = requestAnimationFrame(() => {
      ipc.trayWidgetReady().catch((err: unknown) => console.error("widget ready failed", err));
    });
    return () => cancelAnimationFrame(frame);
  }, [complete]);

  useEffect(() => {
    ensureCoreStatus();
    ensureLibrary();
    ensureCloudStatus(false);
    ensureGameMode();
    void loadServices();
    // Hidden for half an hour (or while something downloads), the page is still there; refresh live numbers each time it is shown.
    const onFocus = () => {
      void useCoreStatus.getState().refresh();
      void useCloud.getState().refreshStatus();
      void loadServices();
      // Asked, not only followed: the page may have slept through the event.
      void loadGameMode();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") ipc.toggleTrayWidget().catch((err: unknown) => console.error("hide widget failed", err));
    };
    window.addEventListener("focus", onFocus);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  return (
    <div className="relative flex h-full flex-col overflow-hidden border border-hairline bg-canvas">

      <header className="relative flex h-14 shrink-0 items-center gap-3 px-4">
        <div className="grid size-8 place-items-center rounded-lg border border-card-border bg-surface">
          <LogoMark size={20} />
        </div>
        <div className="min-w-0">
          <p className="text-[13px] font-semibold leading-tight text-foreground">Vanta Deck</p>
          <p className="mt-0.5 flex items-center gap-1.5 text-[12px] text-muted-foreground">
            <StatusDot tone={running ? "ok" : "idle"} />
            {running ? w.runningInBackground : snapshot.state === "loading" ? w.connecting : w.preview}
          </p>
        </div>
        <DpiBadge compact className="ml-auto" />
        <Button variant="ghost" size="icon" className="ml-auto [[role=img]+&]:ml-0" aria-label={w.openMain} title={w.openMain} onClick={openMain}>
          <Maximize2 />
        </Button>
      </header>

      <div className="relative flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden px-3 pb-2.5">
        <CloudCard />
        <DownloadsArea onCards={setCards} />
        <QuickLaunch rowCount={gameRows} />
      </div>

      <footer className="relative grid shrink-0 grid-cols-[1fr_auto] gap-2 border-t border-hairline p-3">
        <Button variant="primary" onClick={openMain}>
          <AppWindow />
          {w.openMain}
        </Button>
        <Button variant="ghost" onClick={quit}>
          <Power />
          {w.quit}
        </Button>
      </footer>
      <WidgetNotices />
    </div>
  );
}

/** Which download cards stand (each takes a game row) and whether Rust has answered. */
interface DownloadCards {
  downloads: boolean;
  install: boolean;
  loaded: boolean;
}

const NO_CARDS: DownloadCards = { downloads: false, install: false, loaded: false };

/**
 * The live downloads and install. Every progress tick renders this part only;
 * the widget hears (before paint) just when a card comes or goes, or the first
 * answer arrives.
 */
function DownloadsArea({ onCards }: { onCards: (cards: DownloadCards) => void }) {
  const t = useT();
  const downloads = useTorrentStatus();
  const showDownloads = downloads.lead !== null;
  const installing = downloads.install !== null;
  const { loaded } = downloads;
  useLayoutEffect(() => onCards({ downloads: showDownloads, install: installing, loaded }), [onCards, showDownloads, installing, loaded]);

  return (
    <>
      {/* Spoken when something starts or ends; the numbers change every second. */}
      <p role="status" className="sr-only">
        {t.overview.activity.status(downloads.active, downloads.install?.name ?? null)}
      </p>
      {downloads.install ? <InstallCard install={downloads.install} /> : null}
      {showDownloads ? <DownloadsCard status={downloads} compact={downloads.install !== null} /> : null}
    </>
  );
}

/** Live Cloud Save line: the job in flight, else the last sync. */
function CloudCard() {
  const t = useT();
  const w = t.tray;
  const status = useCloud((s) => s.status);
  const jobs = useCloud((s) => s.jobs);
  const active = Object.values(jobs).find((j) => isActivePhase(j.phase));
  const connected = status?.connected ?? false;
  const [uploading, setUploading] = useState(false);
  const runBackupAll = async () => {
    setUploading(true);
    await backupAll();
    setUploading(false);
  };

  let line: ReactNode;
  if (active) {
    line = (
      <>
        {t.cloud.phases[active.phase]}: {active.title}
        {active.progress !== null ? <span className="numeric">, {t.common.percent(Math.round(active.progress * 100))}</span> : null}
      </>
    );
  } else if (connected) {
    line = status?.lastSyncAt ? w.lastBackup(formatAgo(status.lastSyncAt)) : w.noBackupYet;
  } else {
    line = status === null ? "…" : w.disconnected;
  }

  return (
    <WidgetCard>
      <IconTile>
        <CloudUpload />
      </IconTile>
      <div className="min-w-0 flex-1" aria-live="polite">
        <p className="text-[13px] font-medium text-foreground">{t.cloud.title}</p>
        <p className={cn("mt-0.5 truncate text-[12px]", active ? "text-brand" : "text-muted-foreground")}>{line}</p>
      </div>
      {connected ? (
        <Button
          size="sm"
          className="h-7 gap-1.5 px-2.5 text-[12px]"
          title={w.backupAllTitle}
          aria-label={w.backupAll}
          onClick={() => void runBackupAll()}
          disabled={uploading || active !== undefined}
        >
          {uploading ? <VantaLoader tone="mono" /> : null}
          {w.backup}
        </Button>
      ) : (
        <Button size="sm" className="h-7 px-2.5 text-[12px]" onClick={openMain}>
          {w.connect}
        </Button>
      )}
    </WidgetCard>
  );
}

/** Only while a game is being installed: which one, and how far. */
function InstallCard({ install }: { install: InstallProgress }) {
  const w = useT().tray;
  return (
    <WidgetCard>
      <IconTile>
        <PackageOpen className="text-work-install" />
      </IconTile>
      <div className="min-w-0 flex-1">
        <button
          type="button"
          onClick={openDownloads}
          title={install.name}
          aria-label={`${w.installing}: ${install.name}. ${w.openDownloads}`}
          className="block max-w-full truncate rounded text-left text-[13px] font-medium text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          {install.name}
        </button>
        <InstallLine install={install} className="mt-1.5" />
      </div>
    </WidgetCard>
  );
}

/**
 * Only while something is downloading, stopped by an error or paused: count,
 * the lead download, total speed, one-tap pause/resume. `compact` leaves the
 * link out (the install card above has one).
 */
function DownloadsCard({ status, compact }: { status: TorrentStatus; compact: boolean }) {
  const { lead, active, paused, failed, speed } = status;
  const w = useT().tray;
  const [busy, setBusy] = useState(false);
  if (lead === null) return null;
  const pausing = active > 0;

  const toggle = async () => {
    setBusy(true);
    try {
      await (pausing ? ipc.torrents.pauseAll() : ipc.torrents.resumeAll());
    } catch (err) {
      console.error("downloads toggle failed", errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <WidgetCard>
      <IconTile>
        <Download className={active > 0 ? "text-work-download" : undefined} />
      </IconTile>
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2 text-[13px] font-medium whitespace-nowrap text-foreground">
          {w.downloads}
          <span className="min-w-0 truncate text-[12px] font-normal text-muted-foreground tabular-nums">
            {[active > 0 ? w.activeCount(active) : "", failed > 0 ? w.failedCount(failed) : "", active + failed === 0 ? w.pausedCount(paused) : ""].filter(Boolean).join(" · ")}
          </span>
        </p>
        <p className="mt-0.5 flex items-center gap-2 text-[12px] whitespace-nowrap text-muted-foreground">
          <span className="min-w-0 truncate" title={lead.name}>
            {lead.name}
          </span>
          {active > 0 ? (
            <span className="numeric ml-auto inline-flex shrink-0 items-center gap-0.5" title={w.totalSpeed}>
              <ArrowDown className="size-3" aria-hidden />
              {formatSpeed(speed)}
            </span>
          ) : null}
        </p>
        <ProgressBar className="mt-1.5" label={w.progress(lead.name)} value={rowRatio(lead)} state={rowBarState(lead)} work="download" />
        {compact ? null : (
          <button
            type="button"
            onClick={openDownloads}
            className="group mt-1.5 inline-flex items-center gap-1 rounded text-[12px] font-medium text-brand outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
          >
            {w.openDownloads}
            <ArrowRight className="size-3 transition-transform group-hover:translate-x-0.5" aria-hidden />
          </button>
        )}
      </div>
      <Button
        size="icon"
        variant="secondary"
        disabled={busy}
        aria-label={pausing ? w.pauseAll : w.resumeAll}
        title={pausing ? w.pause : w.resume}
        onClick={() => void toggle()}
      >
        {pausing ? <Pause /> : <Play />}
      </Button>
    </WidgetCard>
  );
}

/** Running games first (live timer), then the last played / newest: three rows, one less for each card above. */
function QuickLaunch({ rowCount }: { rowCount: number }) {
  const t = useT();
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const live = games.filter((g) => g.id in running);
  const { games: recent, played } = featuredGames(
    games.filter((g) => !(g.id in running)),
    rowCount,
  );
  const rows = [...live, ...recent].slice(0, rowCount);

  return (
    <section aria-labelledby="quick-launch" className="card-edge flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border border-card-border bg-surface p-1">
      <div className="flex items-center gap-2 pt-0.5 pr-1 pb-1 pl-1.5">
        <h2 id="quick-launch" className="text-[12px] text-faint">
          {live.length > 0 || played ? t.tray.lastPlayed : t.tray.lastAdded}
        </h2>
        {/* Game mode (Step 16.16): on the heading's row, so it costs no game row. */}
        <GameModePill className="ml-auto" />
      </div>
      {rows.length === 0 ? (
        <p className="px-1.5 pb-2 text-[13px] text-muted-foreground">{t.tray.empty}</p>
      ) : (
        <ul>
          {rows.map((game) => {
            const startedAt = running[game.id];
            return (
              <li key={game.id} className="flex items-center gap-3 rounded-[11px] px-1.5 py-1 hover:bg-elevated">
                <GameCover game={game} className="w-8 shrink-0 rounded-[7px] border border-hairline" />
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[13px] font-medium text-foreground" title={game.title}>
                    {game.title}
                  </p>
                  <p className="truncate text-[12px] text-muted-foreground">
                    {startedAt !== undefined ? (
                      <span className="numeric text-brand">
                        <SessionClock startedAt={startedAt} />
                      </span>
                    ) : (
                      <span className="numeric">{formatLastPlayed(game.lastPlayedAt)}</span>
                    )}
                  </p>
                </div>
                {startedAt !== undefined ? (
                  <PlayingBadge />
                ) : (
                  <Button size="icon" variant="primary" aria-label={t.library.playTitle(game.title)} onClick={() => void launchGame(game)}>
                    <Play className="fill-primary-foreground stroke-primary-foreground" />
                  </Button>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function WidgetNotices() {
  const notices = useNotices((s) => s.notices);
  const dismiss = useNotices((s) => s.dismiss);
  return <NoticeStack notices={notices} onDismiss={dismiss} className="right-3 bottom-[72px] w-[calc(100vw-24px)]" />;
}

function WidgetCard({ children }: { children: ReactNode }) {
  return <section className="card-edge flex shrink-0 items-center gap-3 rounded-xl border border-card-border bg-surface px-3 py-2.5">{children}</section>;
}

function IconTile({ children }: { children: ReactNode }) {
  return (
    <div
      aria-hidden
      className="grid size-8 shrink-0 place-items-center rounded-lg bg-elevated text-muted-foreground [&_svg]:size-4"
    >
      {children}
    </div>
  );
}
