import { ArrowDown, LibraryBig, Pause, Play, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useLayoutEffect, useState } from "react";
import { backupAll, ensureCloudStatus, formatAgo, useCloud } from "@/app/cloud";
import { ensureGameMode, loadGameMode, setGameMode, useGameMode } from "@/app/game-mode";
import { hasFailure } from "@/app/game-mode-view";
import { ensureLibrary, formatLastPlayed, formatPlaytime, launchGame, useLibrary } from "@/app/library";
import { loadServices, useServices } from "@/app/network-services";
import { notify, useNotices } from "@/app/notices";
import { InkArt } from "@/components/brand/InkArt";
import { LogoMark } from "@/components/brand/LogoMark";
import { GameCover } from "@/components/game/GameCover";
import { SessionClock } from "@/components/game/SessionClock";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Figure } from "@/components/ui/figure";
import { NoticeStack } from "@/components/ui/notice-stack";
import { ProgressBar, ShelfStroke } from "@/components/ui/progress-bar";
import { Switch } from "@/components/ui/switch";
import { useT } from "@/i18n";
import { isActivePhase } from "@/lib/cloud-sync";
import { formatEta, formatPercent, formatSpeed, formatWholePercent } from "@/lib/format";
import { mark, pageMarks } from "@/lib/page-marks";
import { awaitedFrom } from "@/lib/stores";
import { errorMessage, type Game, ipc, type LinkedPage } from "@/lib/tauri";
import { isInstalling, summarizeDownloads } from "@/lib/torrent-summary";
import { cn } from "@/lib/utils";
import { ensureTorrents, loadTorrents, useTorrents } from "./torrents";
import { bringForward, lastGame, modePausedDownloads, modeSentence, type PanelWork, panelWork, playingGame, shelfGames } from "./tray-view";

function openMain(page: LinkedPage | null = null) {
  ipc.showMainWindow(page).catch((err: unknown) => console.error("show main failed", err));
}

const COVER = "rounded-md border border-hairline";
/** A quiet action in words, at the end of its line. */
const WORD = "h-7 shrink-0 rounded-md px-1.5 text-[12px] font-medium text-brand outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60";

/**
 * 360×470 flyout, one sheet of paper: the last (or the running) game stands
 * on a brush stroke, the ones before it on the shelf below. The same stroke
 * is the progress of what downloads or installs. Every part has a fixed
 * height, so nothing moves when the state changes. One primary button.
 * Rust hides it on blur or Esc.
 */
export function TrayWidget() {
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const load = useLibrary((s) => s.load);
  const runningRead = useLibrary((s) => s.runningRead);
  const cloudLoaded = useCloud((s) => s.load !== "loading");
  const gameModeRead = useGameMode((s) => s.read);
  const torrentsLoaded = useTorrents((s) => s.loaded);
  const complete = load !== "loading" && runningRead && cloudLoaded && torrentsLoaded && gameModeRead;
  /** The game brought to the front by a click, until the panel closes. */
  const [picked, setPicked] = useState<string | null>(null);

  const playing = playingGame(games, running);
  const main = playing?.game ?? lastGame(games);

  useLayoutEffect(() => mark("commit"), []);

  // Rust builds the window hidden and shows it once everything stands: no empty sheet, nothing that moves.
  useEffect(() => {
    if (!complete) return;
    mark("data");
    const frame = requestAnimationFrame(() => {
      ipc.trayWidgetReady(pageMarks()).catch((err: unknown) => console.error("widget ready failed", err));
    });
    return () => cancelAnimationFrame(frame);
  }, [complete]);

  useEffect(() => {
    ensureLibrary();
    ensureCloudStatus(false);
    ensureGameMode();
    ensureTorrents();
    void loadServices();
    // The hidden page stays for a while and may sleep through an event: everything it shows is asked again.
    const onFocus = () => {
      void useLibrary.getState().refresh();
      void useCloud.getState().refreshStatus();
      void loadServices();
      void loadGameMode();
      void loadTorrents();
    };
    const onBlur = () => setPicked(null);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.repeat) ipc.toggleTrayWidget().catch((err: unknown) => console.error("hide widget failed", err));
    };
    window.addEventListener("focus", onFocus);
    window.addEventListener("blur", onBlur);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("focus", onFocus);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  let body: ReactNode = null;
  if (main !== null) {
    const { front, shelf } = bringForward(main, shelfGames(games, running, main), picked);
    body = (
      <>
        <Front game={front} startedAt={running[front.id] ?? null} />
        <Work live={playing !== null} />
        <Shelf games={shelf} onPick={setPicked} />
      </>
    );
  } else if (load !== "loading") {
    body = (
      <>
        <Nothing unread={load === "offline"} />
        <WorkAlone />
      </>
    );
  }

  return (
    <div className="paper-ground relative flex h-full flex-col overflow-hidden border border-hairline-strong">
      <Header />
      <WorkStatus />
      {body}
      <SavesLine />
      <WidgetNotices />
    </div>
  );
}

function Header() {
  const t = useT();
  const view = useGameMode((s) => s.view);
  const switching = useGameMode((s) => s.switching);
  const failed = hasFailure(view);
  return (
    <header className="flex h-12 shrink-0 items-center gap-2.5 pr-2 pl-4">
      <LogoMark size={20} />
      <p className="text-[13px] font-semibold text-foreground">Vanta Deck</p>
      <label className={cn("mr-1.5 ml-auto flex items-center gap-2 text-[12px]", failed ? "text-warning" : "text-muted-foreground")}>
        {t.gameMode.title}
        <Switch
          checked={view?.on === true}
          pending={view === null}
          aria-label={t.gameMode.title + (failed ? t.gameMode.stepFailed : "")}
          aria-busy={switching}
          className={switching ? "cursor-progress" : undefined}
          onCheckedChange={(on) => void setGameMode(on)}
        />
      </label>
      <Button variant="ghost" size="sm" className="h-7 rounded-sm px-2 text-[12px]" aria-label={t.tray.openMain} title={t.tray.openMain} onClick={() => openMain()}>
        {t.tray.open}
      </Button>
    </header>
  );
}

/**
 * The game in front: its cover on the stroke, what it is and the one thing to
 * do with it. The name starts at the cover's top and what can be done ends at
 * its foot: a long name grows into the room between, the button stays put.
 */
function Front({ game, startedAt }: { game: Game; startedAt: number | null }) {
  return (
    <section className="flex h-[194px] shrink-0 gap-4 px-4 pt-1">
      {/* Over the stroke, so that it stands on it. */}
      <GameCover key={game.id} game={game} eager className={cn(COVER, "z-10 h-full shrink-0 rounded-b-[3px]")} />
      <div className="flex min-w-0 flex-1 flex-col pt-0.5 pb-3.5">
        <h1 aria-live="polite" className={cn("text-[20px] leading-tight font-semibold tracking-[-0.01em] text-foreground", startedAt === null ? "line-clamp-3" : "line-clamp-2")} title={game.title}>
          {game.title}
        </h1>
        {startedAt === null ? (
          <>
            <Played game={game} />
            <PlayButton key={game.id} game={game} />
          </>
        ) : (
          <>
            <ModeSentence />
            <Session game={game} startedAt={startedAt} />
          </>
        )}
      </div>
    </section>
  );
}

/** When it was last played and for how long in all; what is not known has no row. */
function Played({ game }: { game: Game }) {
  const w = useT().tray;
  const total = formatPlaytime(game.totalPlaytimeSecs);
  if (game.lastPlayedAt === null && total === null) return <p className="mt-3 text-[12px] text-muted-foreground">{w.notPlayed}</p>;
  return (
    <dl className="mt-3 grid grid-cols-[auto_minmax(0,1fr)] items-baseline gap-x-3 gap-y-1 text-[12px]">
      {game.lastPlayedAt === null ? null : (
        <>
          <dt className="text-muted-foreground">{w.lastPlayed}</dt>
          <dd className="truncate text-foreground tabular-nums first-letter:uppercase">{formatLastPlayed(game.lastPlayedAt)}</dd>
        </>
      )}
      {total === null ? null : (
        <>
          <dt className="text-muted-foreground">{w.totalTime}</dt>
          <dd className="numeric truncate text-foreground"><Figure>{total}</Figure></dd>
        </>
      )}
    </dl>
  );
}

function PlayButton({ game }: { game: Game }) {
  const t = useT().library;
  const [asked, setAsked] = useState(false);
  const play = async () => {
    setAsked(true);
    await launchGame(game);
    setAsked(false);
  };
  return (
    <Button variant="primary" size="sm" className="mt-auto h-9 w-full rounded-sm" disabled={asked} aria-label={t.playTitle(game.title)} onClick={() => void play()}>
      {t.play}
    </Button>
  );
}

/** While it runs: the brush mark of "playing" and the clock. */
function Session({ game, startedAt }: { game: Game; startedAt: number }) {
  const t = useT().library;
  const awaited = useLibrary((s) => game.id in s.awaiting);
  return (
    <div className="mt-auto">
      <div className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
        <InkArt name="statePlaying" width={16} className="text-brand" />
        <p className="truncate">{awaited ? t.awaiting(awaitedFrom(game)) : t.playing}</p>
      </div>
      <p className="numeric mt-1.5 text-[28px] leading-none tracking-[-0.02em] text-foreground">
        {/* No clock before the game is there; its place is kept. */}
        {awaited ? <span className="text-faint">—</span> : <SessionClock startedAt={startedAt} />}
      </p>
    </div>
  );
}

/** What game mode did, read only; what it could not do comes first. */
function ModeSentence() {
  const m = useT();
  const view = useGameMode((s) => s.view);
  const dpi = useServices((s) => s.services?.dpi.state ?? null);
  const said = modeSentence(view, dpi, m);
  if (said === null) return null;
  return (
    <p className="mt-1.5 line-clamp-2 text-[12px] text-muted-foreground" title={[said.failed, said.done].filter(Boolean).join(" ")}>
      {said.failed ? <span className="text-warning">{said.failed} </span> : null}
      {said.done}
    </p>
  );
}

/** Every progress tick renders the parts that ask here, not the covers. */
function usePanelWork(): PanelWork | null {
  const rows = useTorrents((s) => s.rows);
  const install = useTorrents((s) => s.install);
  const byMode = useGameMode((s) => modePausedDownloads(s.view));
  return panelWork(summarizeDownloads(rows), install, byMode);
}

/** Spoken when something starts or ends; the numbers change every second. */
function WorkStatus() {
  const t = useT();
  const active = useTorrents((s) => summarizeDownloads(s.rows).active);
  const installing = useTorrents((s) => (isInstalling(s.install) ? s.install.name : null));
  return (
    <p role="status" className="sr-only">
      {t.overview.activity.status(active, installing)}
    </p>
  );
}

/** The stroke the cover stands on and the line under it. Paused work is not drawn: its share stays in the text. */
function Work({ live }: { live: boolean }) {
  const w = useT().tray;
  const work = usePanelWork();
  return (
    <>
      <div className="-mt-[2px] shrink-0 px-3">{work !== null && work.state !== "muted" ? <WorkStroke work={work} /> : <ShelfStroke live={live} />}</div>
      <div className="flex h-12 shrink-0 items-center px-4 text-[12px] text-muted-foreground">{work ? <WorkText work={work} /> : w.shelf}</div>
    </>
  );
}

/** Without a game the work still shows, on a line of its own. */
function WorkAlone() {
  const work = usePanelWork();
  if (work === null) return null;
  return (
    <div className="mx-4 flex h-[70px] shrink-0 flex-col justify-center gap-1 border-t border-hairline">
      <WorkText work={work} />
      <div className="-mx-1">{work.state === "muted" ? <ShelfStroke live={false} /> : <WorkStroke work={work} />}</div>
    </div>
  );
}

function WorkStroke({ work }: { work: PanelWork }) {
  const w = useT().tray;
  return <ProgressBar look="shelf" label={w.progress(work.name)} value={work.ratio} state={work.state} work={work.kind} />;
}

/** How far, large under the stroke that draws it; what; then how fast and how long still. Each has its place in every state. */
function WorkText({ work }: { work: PanelWork }) {
  const m = useT();
  const w = m.tray;
  const word = w.work[work.word];
  const left = work.etaSecs === null ? null : m.torrent.eta.left(formatEta(work.etaSecs));
  // The arrow and the speed say that it downloads; every other state is said in words.
  const speed = work.word === "downloading" ? work.speed : null;
  return (
    <div className="flex min-w-0 flex-1 items-center gap-3 text-[12px] leading-[18px]">
      {/* As wide as "%100". */}
      <p className={cn("numeric w-11 shrink-0 text-[20px] leading-none tracking-[-0.05em]", work.ratio === null || work.state === "muted" ? "text-muted-foreground" : work.state === "error" ? "text-destructive" : "text-foreground")}>
        {work.ratio === null ? "—" : formatWholePercent(Math.floor(work.ratio * 100 + 1e-6))}
      </p>
      <div className="min-w-0 flex-1">
        <button
          type="button"
          title={work.name}
          aria-label={`${work.name}. ${w.openDownloads}`}
          onClick={() => openMain("downloads")}
          className="block max-w-full truncate rounded text-left text-[13px] font-medium text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          {work.name}
        </button>
        <p className="flex min-w-0 gap-2.5 text-muted-foreground tabular-nums">
          {speed === null ? (
            <span className="truncate">{left === null ? word : `${word}, ${left}`}</span>
          ) : (
            <>
              <span className="numeric flex shrink-0 items-center gap-1 text-foreground">
                <ArrowDown className="size-3 text-work-download" aria-hidden />
                <Figure>{formatSpeed(speed)}</Figure>
              </span>
              <span className="truncate">{left ?? word}</span>
            </>
          )}
          {work.others > 0 ? (
            <span className="shrink-0 text-faint" title={w.othersToo(work.others)}>
              +{work.others}
            </span>
          ) : null}
        </p>
      </div>
      {work.action === null ? null : <PauseAll action={work.action} />}
    </div>
  );
}

/** Pause everything that runs, else resume everything paused (the tray's only download commands). One button, one place. */
function PauseAll({ action }: { action: "pause" | "resume" }) {
  const w = useT().tray;
  const [busy, setBusy] = useState(false);
  const pausing = action === "pause";
  const Icon = pausing ? Pause : Play;
  const toggle = async () => {
    setBusy(true);
    try {
      await (pausing ? ipc.torrents.pauseAll() : ipc.torrents.resumeAll());
    } catch (e) {
      notify({ tone: "error", title: pausing ? w.pauseFailed : w.resumeFailed, message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Button
      size="icon"
      className="shrink-0 rounded-sm"
      disabled={busy}
      aria-label={pausing ? w.pauseAll : w.resumeAll}
      title={pausing ? w.pauseAll : w.resumeAll}
      onClick={() => void toggle()}
    >
      <Icon className="size-3.5" aria-hidden />
    </Button>
  );
}

/** The games before it. A click only brings one to the front; "Oyna" starts it. */
function Shelf({ games, onPick }: { games: readonly Game[]; onPick: (id: string) => void }) {
  const w = useT().tray;
  return (
    <ul aria-label={w.shelf} className="flex min-h-0 flex-1 gap-3 px-4">
      {games.map((game, place) => (
        // By place: the two that change places swap their pictures, and the keyboard stays where it is.
        <li key={place} className="w-[73px]">
          <button
            type="button"
            title={game.title}
            aria-label={w.bringForward(game.title)}
            onClick={() => onPick(game.id)}
            className="block w-full rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            {game.coverPath ? (
              <GameCover key={game.id} game={game} eager className={COVER} />
            ) : (
              // Without a picture it carries its title, as a book does.
              <span className={cn(COVER, "block aspect-[2/3] overflow-hidden bg-elevated p-1 pt-1.5 text-left text-[11px] leading-[1.35] tracking-[-0.02em] wrap-anywhere text-foreground")}>
                <span className="line-clamp-5">{game.title}</span>
              </span>
            )}
          </button>
        </li>
      ))}
    </ul>
  );
}

/** No game yet, or the library could not be read: two different things, each with its own way on. */
function Nothing({ unread }: { unread: boolean }) {
  const w = useT().tray;
  return (
    <EmptyState
      icon={unread ? TriangleAlert : LibraryBig}
      art={unread ? "errorBlot" : "library"}
      title={unread ? w.unread : w.empty}
      description={unread ? w.unreadHint : w.emptyHint}
      className="min-h-0 flex-1 rounded-none border-0 px-4 py-0 [&>p]:text-balance"
    >
      <Button variant="primary" size="sm" className="mt-4 rounded-sm px-4" onClick={() => (unread ? void useLibrary.getState().refresh() : openMain("library"))}>
        {unread ? w.retry : w.addGames}
      </Button>
    </EmptyState>
  );
}

/** One line: the last backup (or the one in flight), the DPI engine in words, and "Yedekle", which keeps its place. */
function SavesLine() {
  const t = useT();
  const w = t.tray;
  const status = useCloud((s) => s.status);
  const job = useCloud((s) => Object.values(s.jobs).find((j) => isActivePhase(j.phase)));
  const [asked, setAsked] = useState(false);
  const connected = status?.connected ?? false;
  const busy = asked || job !== undefined || status?.backupAll != null;
  const backup = async () => {
    setAsked(true);
    await backupAll();
    setAsked(false);
  };

  let line: string;
  if (job) line = `${t.cloud.phases[job.phase]}: ${job.title}${job.progress === null ? "" : `, ${formatPercent(job.progress)}`}`;
  else if (busy) line = w.backingUp;
  else if (status === null) line = w.cloudUnread;
  else if (connected) line = status.lastSyncAt ? w.lastBackup(formatAgo(status.lastSyncAt)) : w.noBackupYet;
  else line = status.connectionLost ? w.connectionLost : w.disconnected;

  return (
    <div className="mx-4 flex h-11 shrink-0 items-center gap-3 border-t border-hairline text-[12px] text-muted-foreground">
      <span className="min-w-0 flex-1 truncate tabular-nums" title={line}>
        {line}
      </span>
      <DpiWord />
      {status === null ? null : connected ? (
        <button type="button" className={cn(WORD, "-mx-1.5")} disabled={busy} title={w.backupAll} aria-label={w.backupAll} onClick={() => void backup()}>
          {w.backup}
        </button>
      ) : (
        <button type="button" className={cn(WORD, "-mx-1.5")} title={w.connectDrive} aria-label={w.connectDrive} onClick={() => openMain("cloud-save")}>
          {w.connect}
        </button>
      )}
    </div>
  );
}

/** Read only, in words: a lone dot says neither on nor off. Nothing while the engine is not installed. */
function DpiWord() {
  const w = useT().tray.dpi;
  const state = useServices((s) => s.services?.dpi.state ?? "notInstalled");
  if (state === "notInstalled") return null;
  const look = state === "error" || state === "needsElevation";
  return <span className={cn("shrink-0", look ? "text-warning" : "text-faint")}>{look ? w.look : state === "running" ? w.on : w.off}</span>;
}

function WidgetNotices() {
  const notices = useNotices((s) => s.notices);
  const dismiss = useNotices((s) => s.dismiss);
  return <NoticeStack notices={notices} onDismiss={dismiss} className="right-3 bottom-14 w-[calc(100vw-24px)]" />;
}
