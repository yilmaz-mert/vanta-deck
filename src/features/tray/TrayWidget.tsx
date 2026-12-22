import { AppWindow, ArrowDown, CloudUpload, Download, Library, Maximize2, PackageOpen, Pause, Play, Power } from "lucide-react";
import { Fragment, type ReactNode, useEffect, useLayoutEffect, useState } from "react";
import { backupAll, ensureCloudStatus, formatAgo, useCloud } from "@/app/cloud";
import { ensureCoreStatus, useCoreStatus } from "@/app/core-status";
import { ensureLibrary, formatLastPlayed, formatPlaytime, launchGame, useLibrary } from "@/app/library";
import { ensureGameMode, loadGameMode, useGameMode } from "@/app/game-mode";
import { partLines } from "@/app/game-mode-view";
import { loadServices, useServices } from "@/app/network-services";
import { useNotices } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { LogoMark } from "@/components/brand/LogoMark";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { SessionClock } from "@/components/game/SessionClock";
import { DpiBadge } from "@/components/network/DpiBadge";
import { Button } from "@/components/ui/button";
import { NoticeStack } from "@/components/ui/notice-stack";
import { type ProgressLook, ProgressBar } from "@/components/ui/progress-bar";
import { GameModePill } from "@/features/game-mode/GameModePill";
import { OnFor } from "@/features/game-mode/OnFor";
import { useT } from "@/i18n";
import { isActivePhase } from "@/lib/cloud-sync";
import { formatEta, formatPercent, formatSpeed } from "@/lib/format";
import { mark, pageMarks } from "@/lib/page-marks";
import { errorMessage, type Game, type GameModeView, type InstallProgress, ipc } from "@/lib/tauri";
import { installBarState, installRatio, rowBarState, rowRatio } from "@/lib/torrent-summary";
import { cn } from "@/lib/utils";
import { fitRows, lastGame, librarySummary, listGames, nowCard, playingGame, type Work } from "./tray-view";
import { type TorrentStatus, useTorrentStatus } from "./useTorrentStatus";

function openMain() {
  ipc.showMainWindow().catch((err: unknown) => console.error("show main failed", err));
}

function openDownloads() {
  ipc.showMainWindow("downloads").catch((err: unknown) => console.error("show downloads failed", err));
}

function quit() {
  ipc.quitApp().catch((err: unknown) => console.error("quit failed", err));
}

/** One row of the quiet list (`h-12`): a 28 px cover (2:3) and 3 px above and below. */
const ROW_PX = 48;

/**
 * 360×470 Windows 11–style flyout ("Şimdi"): one card for what is happening,
 * a quiet list of games under it, a one-line status, a ghost footer. Fixed
 * layout: never scrolls; the list shows only the rows that fit whole. One
 * primary button at a time; ink only in the logo and the drawn progress.
 * Hides on blur (Rust) or Esc.
 */
export function TrayWidget() {
  const w = useT().tray;
  const snapshotLoaded = useCoreStatus((s) => s.snapshot.state !== "loading");
  // Only whether an install or a download stands, not the numbers: those change every second, in `NowCard` alone.
  const [work, setWork] = useState<WorkReport>(NO_WORK);
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const gamesLoaded = useLibrary((s) => s.load !== "loading");
  const cloudLoaded = useCloud((s) => s.load !== "loading");
  const gameModeRead = useGameMode((s) => s.read);
  const complete = snapshotLoaded && gamesLoaded && cloudLoaded && work.loaded && gameModeRead;

  const playing = playingGame(games, running);
  const idle = playing === null && !work.installing && !work.downloads ? lastGame(games) : null;
  const [listRef, rowCount] = useFitRows();
  const rows = listGames(games, running, playing?.game.id ?? idle?.id ?? null, rowCount);

  useLayoutEffect(() => mark("commit"), []);

  // Rust builds the window hidden and shows it once everything stands: no empty card, nothing that moves.
  useEffect(() => {
    if (!complete) return;
    mark("data");
    const frame = requestAnimationFrame(() => {
      ipc.trayWidgetReady(pageMarks()).catch((err: unknown) => console.error("widget ready failed", err));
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
      <header className="flex h-12 shrink-0 items-center gap-2.5 pr-2 pl-4">
        <LogoMark size={20} />
        <p className="text-[13px] font-semibold text-foreground">Vanta Deck</p>
        <GameModePill className="ml-auto" />
        <Button variant="ghost" size="icon" aria-label={w.openMain} title={w.openMain} onClick={openMain}>
          <Maximize2 />
        </Button>
      </header>

      <NowCard playing={playing} idle={idle} games={games} onWork={setWork} />

      <ul ref={listRef} className="min-h-0 flex-1 overflow-hidden px-2 pt-1.5">
        {rows.map((game) => (
          <GameRow key={game.id} game={game} startedAt={running[game.id]} />
        ))}
      </ul>

      <StatusLine />

      <footer className="flex shrink-0 items-center gap-1 border-t border-hairline px-3 pt-2 pb-3">
        <Button variant="ghost" size="sm" onClick={openMain}>
          <AppWindow />
          {w.openMain}
        </Button>
        <Button variant="ghost" size="sm" className="ml-auto" onClick={quit}>
          <Power />
          {w.quit}
        </Button>
      </footer>
      <WidgetNotices />
    </div>
  );
}

/** What runs, and whether Rust has answered (the panel is not shown before). */
interface WorkReport extends Work {
  loaded: boolean;
}

const NO_WORK: WorkReport = { installing: false, downloads: false, loaded: false };

/** How many whole rows fit in the list: measured before the first paint and whenever the card above changes height. */
function useFitRows(): [(el: HTMLUListElement | null) => void, number] {
  const [el, setEl] = useState<HTMLUListElement | null>(null);
  const [count, setCount] = useState(0);
  useLayoutEffect(() => {
    if (!el) return;
    const measure = () => {
      const top = Number.parseFloat(getComputedStyle(el).paddingTop) || 0;
      setCount(fitRows(el.clientHeight - top, ROW_PX));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [el]);
  return [setEl, count];
}

/**
 * What is happening now: a running game, an install, the downloads or the
 * last game, and one more thing under it. Every progress tick renders this
 * part only; the widget hears (before paint) just when an install or a
 * download comes or goes, or the first answer arrives.
 */
function NowCard({
  playing,
  idle,
  games,
  onWork,
}: {
  playing: { game: Game; startedAt: number } | null;
  idle: Game | null;
  games: readonly Game[];
  onWork: (work: WorkReport) => void;
}) {
  const t = useT();
  const status = useTorrentStatus();
  const gameMode = useGameMode((s) => s.view);
  const look: ProgressLook = useUiStore((s) => s.prefs.brushMenu) ? "brush" : "flat";
  const installing = status.install !== null;
  const downloads = status.lead !== null;
  const { loaded } = status;
  useLayoutEffect(() => onWork({ installing, downloads, loaded }), [onWork, installing, downloads, loaded]);

  const { top, below } = nowCard({ playing: playing !== null, hasGames: games.length > 0, work: { installing, downloads }, gameModeOn: gameMode?.on === true });

  let head: ReactNode = null;
  if (top === "playing" && playing) head = <PlayingNow game={playing.game} startedAt={playing.startedAt} />;
  else if (top === "install" && status.install) head = <InstallNow install={status.install} look={look} />;
  else if (top === "downloads") head = <DownloadsNow status={status} look={look} />;
  else if (top === "idle" && idle) head = <IdleNow game={idle} />;
  else if (top === "empty") head = <EmptyNow />;

  let tail: ReactNode = null;
  if (below === "install" && status.install) tail = <InstallBelow install={status.install} look={look} />;
  else if (below === "downloads") tail = <DownloadsBelow status={status} look={look} />;
  else if (below === "gameMode" && gameMode?.on) tail = <GameModeBelow view={gameMode} />;
  else if (below === "summary") {
    const summary = librarySummary(games, Date.now() / 1000);
    // Nothing played yet: no week to tell.
    if (summary.totalSecs >= 60) tail = <SummaryBelow totalSecs={summary.totalSecs} playedLastWeek={summary.playedLastWeek} />;
  }

  return (
    <section className="card-edge mx-3 shrink-0 rounded-xl border border-card-border bg-surface p-3.5">
      {/* Spoken when something starts or ends; the numbers change every second. */}
      <p role="status" className="sr-only">
        {t.overview.activity.status(status.active, status.install?.name ?? null)}
      </p>
      {head}
      {tail === null ? null : (
        <>
          <div aria-hidden className="my-3 h-px bg-hairline" />
          {tail}
        </>
      )}
    </section>
  );
}

const TITLE = "block max-w-full truncate text-left text-[15px] font-semibold tracking-[-0.01em] text-foreground";
const TITLE_LINK = "rounded outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring";
const BIG = "numeric text-[28px] leading-none tracking-[-0.02em]";

function PlayingNow({ game, startedAt }: { game: Game; startedAt: number }) {
  const awaited = useLibrary((s) => game.id in s.awaiting);
  return (
    <div className="flex items-start gap-3.5">
      <GameCover game={game} eager className="w-[52px] shrink-0 rounded-lg border border-hairline" />
      <div className="min-w-0 flex-1">
        <PlayingBadge game={game} />
        <p className={cn(TITLE, "mt-1.5")} title={game.title}>
          {game.title}
        </p>
        <p className={cn(BIG, "mt-2 text-brand")}>
          {/* No clock before the game is there; its place is kept. */}
          {awaited ? <span className="text-faint">—</span> : <SessionClock startedAt={startedAt} />}
        </p>
      </div>
    </div>
  );
}

function InstallNow({ install, look }: { install: InstallProgress; look: ProgressLook }) {
  const m = useT();
  const w = m.tray;
  const e = m.torrent.install.engine;
  const ratio = installRatio(install);
  // What it is doing, in the engine's words; the step only while the engine works.
  const doing = install.cancelRequested ? e.stopping : install.engine === "wizard" ? m.torrent.install.wizardOpen : e.stages[install.stage ?? "preparing"];
  const step = install.step && !install.cancelRequested && install.engine !== "wizard" ? e.stepOf(install.step.index, install.step.total) : null;
  return (
    <>
      <p className="flex items-center gap-1.5 text-[12px] whitespace-nowrap text-muted-foreground">
        <PackageOpen className="size-3.5 shrink-0 text-work-install" aria-hidden />
        <span className="min-w-0 truncate">{doing}</span>
        {step === null ? null : <span className="numeric ml-auto shrink-0 text-faint">{step}</span>}
      </p>
      <button
        type="button"
        onClick={openDownloads}
        title={install.name}
        aria-label={`${w.installing}: ${install.name}. ${w.openDownloads}`}
        className={cn(TITLE, TITLE_LINK, "mt-1")}
      >
        {install.name}
      </button>
      <div className="mt-2.5 flex h-7 items-end gap-2 whitespace-nowrap">
        {ratio !== null ? <span className={cn(BIG, "text-foreground")}>{formatPercent(ratio)}</span> : null}
        {install.etaSecs !== null && !install.cancelRequested ? (
          <span className="numeric ml-auto text-[12px] text-muted-foreground">{m.torrent.eta.left(formatEta(install.etaSecs))}</span>
        ) : null}
      </div>
      <ProgressBar
        className="mt-2.5"
        look={look}
        label={m.torrent.install.engine.progressOf(install.name)}
        value={ratio}
        state={installBarState(install)}
        work="install"
      />
    </>
  );
}

/** Under a running game: the install in one line. */
function InstallBelow({ install, look }: { install: InstallProgress; look: ProgressLook }) {
  const m = useT();
  const w = m.tray;
  const ratio = installRatio(install);
  return (
    <div className="flex items-center gap-2.5">
      <PackageOpen className="size-3.5 shrink-0 text-work-install" aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2 text-[12px] whitespace-nowrap">
          <button
            type="button"
            onClick={openDownloads}
            title={install.name}
            aria-label={`${w.installing}: ${install.name}. ${w.openDownloads}`}
            className={cn("min-w-0 truncate text-left text-foreground", TITLE_LINK)}
          >
            {install.name}
          </button>
          {ratio !== null ? <span className="numeric ml-auto shrink-0 text-muted-foreground">{formatPercent(ratio)}</span> : null}
        </p>
        <ProgressBar
          className="mt-1.5"
          size="sm"
          look={look}
          label={m.torrent.install.engine.progressOf(install.name)}
          value={ratio}
          state={installBarState(install)}
          work="install"
        />
      </div>
    </div>
  );
}

/** Downloads standing besides the lead one. */
const othersOf = ({ active, paused, failed }: TorrentStatus) => Math.max(0, active + paused + failed - 1);

function DownloadsNow({ status, look }: { status: TorrentStatus; look: ProgressLook }) {
  const w = useT().tray;
  const { lead, active, paused, failed, speed } = status;
  if (lead === null) return null;
  const ratio = rowRatio(lead);
  const others = othersOf(status);
  const counts = [active > 0 ? w.activeCount(active) : "", failed > 0 ? w.failedCount(failed) : "", active + failed === 0 ? w.pausedCount(paused) : ""];
  return (
    <>
      <div className="flex h-4 items-center gap-2">
        <p className="flex min-w-0 items-center gap-1.5 text-[12px] whitespace-nowrap text-muted-foreground">
          <Download className={cn("size-3.5 shrink-0", active > 0 ? "text-work-download" : undefined)} aria-hidden />
          {w.downloads}
          <span className="min-w-0 truncate text-faint">{counts.filter(Boolean).join(" · ")}</span>
        </p>
        <PauseAllButton status={status} className="ml-auto" />
      </div>
      <button type="button" onClick={openDownloads} title={lead.name} aria-label={`${lead.name}. ${w.openDownloads}`} className={cn(TITLE, TITLE_LINK, "mt-1 max-w-[calc(100%-40px)]")}>
        {lead.name}
      </button>
      <div className="mt-2.5 flex h-7 items-end gap-2 whitespace-nowrap">
        {ratio !== null ? <span className={cn(BIG, "text-foreground")}>{formatPercent(ratio)}</span> : null}
        {active > 0 ? (
          <span className="numeric ml-auto inline-flex items-center gap-0.5 text-[12px] text-muted-foreground" title={w.totalSpeed}>
            <ArrowDown className="size-3" aria-hidden />
            {formatSpeed(speed)}
          </span>
        ) : null}
      </div>
      <ProgressBar className="mt-2.5" look={look} label={w.progress(lead.name)} value={ratio} state={rowBarState(lead)} work="download" />
      {others > 0 ? <p className="mt-1.5 truncate text-[12px] text-faint">{w.moreDownloads(others)}</p> : null}
    </>
  );
}

/** Under an install or a running game: the lead download in one line, one-tap pause or resume. */
function DownloadsBelow({ status, look }: { status: TorrentStatus; look: ProgressLook }) {
  const w = useT().tray;
  const { lead, active, speed } = status;
  if (lead === null) return null;
  const others = othersOf(status);
  return (
    <div className="flex items-center gap-2.5">
      <Download className={cn("size-3.5 shrink-0", active > 0 ? "text-work-download" : "text-muted-foreground")} aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2 text-[12px] whitespace-nowrap">
          <button
            type="button"
            onClick={openDownloads}
            title={lead.name}
            aria-label={`${lead.name}. ${w.openDownloads}`}
            className={cn("min-w-0 truncate text-left text-foreground", TITLE_LINK)}
          >
            {lead.name}
          </button>
          {active > 0 ? (
            <span className="numeric ml-auto shrink-0 text-muted-foreground" title={w.totalSpeed}>
              {formatSpeed(speed)}
            </span>
          ) : null}
        </p>
        <ProgressBar className="mt-1.5" size="sm" look={look} label={w.progress(lead.name)} value={rowRatio(lead)} state={rowBarState(lead)} work="download" />
        {others > 0 ? <p className="mt-1 truncate text-[11px] text-faint">{w.moreDownloads(others)}</p> : null}
      </div>
      <PauseAllButton status={status} />
    </div>
  );
}

/** Pause everything that runs, else resume everything paused (the tray's only download commands). */
function PauseAllButton({ status, className }: { status: TorrentStatus; className?: string }) {
  const w = useT().tray;
  const [busy, setBusy] = useState(false);
  const pausing = status.active > 0;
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
    <Button
      size="icon"
      variant="secondary"
      className={className}
      disabled={busy}
      aria-label={pausing ? w.pauseAll : w.resumeAll}
      title={pausing ? w.pause : w.resume}
      onClick={() => void toggle()}
    >
      {pausing ? <Pause /> : <Play />}
    </Button>
  );
}

/** While a game runs with game mode on: what it changed, read-only (turning it off is the header's pill). */
function GameModeBelow({ view }: { view: GameModeView }) {
  const t = useT().gameMode;
  const dpi = useServices((s) => s.services?.dpi.state ?? null);
  // The tray does not read the hardware service: fans show what game mode asked for.
  const lines = partLines({ ...view, parts: view.parts.filter((p) => p.outcome !== "untouched") }, { hardware: null, dpi }, t);
  return (
    <>
      <p className="text-[12px] text-faint">
        {t.title} {t.openFor("")}
        <span className="numeric">
          <OnFor since={view.since} />
        </span>
      </p>
      <dl className="mt-1.5 grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-[3px] text-[12px]">
        {lines.map((line) => (
          <Fragment key={line.part}>
            <dt className="text-muted-foreground">{t.parts[line.part]}</dt>
            <dd className={cn("truncate", line.tone === "warn" ? "text-warning" : line.tone === "ok" ? "text-foreground" : "text-faint")}>{line.detail}</dd>
          </Fragment>
        ))}
      </dl>
    </>
  );
}

function IdleNow({ game }: { game: Game }) {
  const m = useT();
  const w = m.tray;
  const total = formatPlaytime(game.totalPlaytimeSecs);
  return (
    <div className="flex items-start gap-3.5">
      <GameCover game={game} eager className="w-[52px] shrink-0 rounded-lg border border-hairline" />
      <div className="min-w-0 flex-1">
        <p className="truncate text-[12px] text-faint">{game.lastPlayedAt !== null ? w.playedWhen(formatLastPlayed(game.lastPlayedAt)) : w.lastAdded}</p>
        <p className={cn(TITLE, "mt-1")} title={game.title}>
          {game.title}
        </p>
        <p className="mt-0.5 truncate text-[12px] text-muted-foreground">
          {total === null ? (
            m.library.neverPlayed
          ) : (
            <>
              {w.total} <span className="numeric">{total}</span>
            </>
          )}
        </p>
        <Button variant="primary" size="sm" className="mt-2.5 h-7 gap-1.5 px-3 text-[12px]" aria-label={m.library.playTitle(game.title)} onClick={() => void launchGame(game)}>
          <Play className="size-3.5 fill-primary-foreground stroke-primary-foreground" />
          {m.library.play}
        </Button>
      </div>
    </div>
  );
}

function SummaryBelow({ totalSecs, playedLastWeek }: { totalSecs: number; playedLastWeek: number }) {
  const w = useT().tray;
  return (
    <div className="flex items-end gap-3">
      <div className="min-w-0 flex-1">
        <p className="text-[12px] text-faint">{w.libraryTime}</p>
        <p className="numeric mt-1.5 truncate text-[20px] leading-none text-foreground">{formatPlaytime(totalSecs)}</p>
      </div>
      <p className="shrink-0 text-[12px] text-muted-foreground">{w.playedLastWeek(playedLastWeek)}</p>
    </div>
  );
}

function EmptyNow() {
  const w = useT().tray;
  return (
    <div className="flex items-start gap-3">
      <div aria-hidden className="grid size-9 shrink-0 place-items-center rounded-lg bg-elevated text-muted-foreground [&_svg]:size-4">
        <Library />
      </div>
      <div className="min-w-0 flex-1">
        <p className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{w.empty}</p>
        <p className="mt-1 text-[12px] text-muted-foreground">{w.emptyHint}</p>
        <Button variant="primary" size="sm" className="mt-3 h-7 px-3 text-[12px]" onClick={openMain}>
          {w.addGames}
        </Button>
      </div>
    </div>
  );
}

/** A game under the card: quiet, one ghost Play (a running one shows its clock instead, one still waited for says so). */
function GameRow({ game, startedAt }: { game: Game; startedAt: number | undefined }) {
  const t = useT();
  const awaited = useLibrary((s) => game.id in s.awaiting);
  return (
    <li className="flex h-12 items-center gap-3 rounded-[11px] px-2 hover:bg-elevated">
      <GameCover game={game} className="w-7 shrink-0 rounded-[6px] border border-hairline" />
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-medium text-foreground" title={game.title}>
          {game.title}
        </p>
        <p className="truncate text-[12px] text-muted-foreground">
          {startedAt !== undefined && !awaited ? (
            <span className="numeric text-brand">
              <SessionClock startedAt={startedAt} />
            </span>
          ) : (
            <span className="numeric">{formatLastPlayed(game.lastPlayedAt)}</span>
          )}
        </p>
      </div>
      {startedAt !== undefined ? (
        <PlayingBadge game={game} />
      ) : (
        <Button size="icon" variant="ghost" aria-label={t.library.playTitle(game.title)} title={t.library.play} onClick={() => void launchGame(game)}>
          <Play />
        </Button>
      )}
    </li>
  );
}

/** One line: the last backup (or the one in flight) with "Yedekle", and the DPI engine's dot. */
function StatusLine() {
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
        {active.progress !== null ? <span className="numeric">, {formatPercent(active.progress)}</span> : null}
      </>
    );
  } else if (connected) {
    line = status?.lastSyncAt ? w.lastBackup(formatAgo(status.lastSyncAt)) : w.noBackupYet;
  } else {
    line = status === null ? "…" : status.connectionLost ? w.connectionLost : w.disconnected;
  }

  return (
    <div className="flex h-9 shrink-0 items-center gap-2 px-4 text-[12px] text-muted-foreground">
      <CloudUpload className="size-3.5 shrink-0" aria-hidden />
      <span className={cn("min-w-0 truncate", active && "text-brand")} aria-live="polite">
        {line}
      </span>
      {connected ? (
        <Button
          variant="ghost"
          className="h-6 shrink-0 gap-1.5 rounded-md px-1.5 text-[12px] text-brand hover:text-brand"
          title={w.backupAllTitle}
          aria-label={w.backupAll}
          onClick={() => void runBackupAll()}
          disabled={uploading || active !== undefined}
        >
          {uploading ? <VantaLoader tone="mono" /> : null}
          {w.backup}
        </Button>
      ) : status === null ? null : (
        <Button variant="ghost" className="h-6 shrink-0 rounded-md px-1.5 text-[12px] text-brand hover:text-brand" onClick={openMain}>
          {w.connect}
        </Button>
      )}
      <DpiBadge compact className="ml-auto border-transparent px-0" />
    </div>
  );
}

function WidgetNotices() {
  const notices = useNotices((s) => s.notices);
  const dismiss = useNotices((s) => s.dismiss);
  return <NoticeStack notices={notices} onDismiss={dismiss} className="right-3 bottom-[72px] w-[calc(100vw-24px)]" />;
}
