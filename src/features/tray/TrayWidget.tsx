import { AppWindow, ArrowDown, ArrowRight, CloudUpload, Download, LoaderCircle, Maximize2, Pause, Play, Power } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { backupAll, ensureCloudStatus, formatAgo, isActivePhase, PHASE_COPY, useCloud } from "@/app/cloud";
import { ensureCoreStatus, useCoreStatus } from "@/app/core-status";
import { ensureLibrary, featuredGames, formatLastPlayed, launchGame, useLibrary } from "@/app/library";
import { useNotices } from "@/app/notices";
import { formatSpeed } from "@/lib/format";
import { GameCover } from "@/components/game/GameCover";
import { SessionClock } from "@/components/game/SessionClock";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { NoticeStack } from "@/components/ui/notice-stack";
import { LogoMark } from "@/components/brand/LogoMark";
import { Button } from "@/components/ui/button";
import { StatusDot } from "@/components/ui/status-dot";
import { errorMessage, ipc } from "@/lib/tauri";
import { type TorrentStatus, useTorrentStatus } from "./useTorrentStatus";
import { cn } from "@/lib/utils";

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
  const snapshot = useCoreStatus((s) => s.snapshot);
  const running = snapshot.state === "ready";
  const downloads = useTorrentStatus();
  const showDownloads = downloads.lead !== null;

  useEffect(() => {
    ensureCoreStatus();
    ensureLibrary();
    ensureCloudStatus(false);
    // The webview stays alive while hidden; refresh live numbers each time it is shown.
    const onFocus = () => {
      void useCoreStatus.getState().refresh();
      void useCloud.getState().refreshStatus();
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
      <div aria-hidden className="ambient-top pointer-events-none absolute inset-x-0 top-0 h-40" />

      <header className="relative flex h-14 shrink-0 items-center gap-3 px-4">
        <div className="grid size-8 place-items-center rounded-lg border border-hairline bg-surface">
          <LogoMark className="size-4 text-foreground" />
        </div>
        <div className="min-w-0">
          <p className="text-[13px] font-semibold leading-tight text-foreground">Vanta Deck</p>
          <p className="mt-0.5 flex items-center gap-1.5 text-[12px] text-muted-foreground">
            <StatusDot tone={running ? "ok" : "idle"} />
            {running ? "Arka planda çalışıyor" : snapshot.state === "loading" ? "Bağlanıyor…" : "Önizleme"}
          </p>
        </div>
        <Button variant="ghost" size="icon" className="ml-auto" aria-label="Ana pencereyi aç" title="Ana pencereyi aç" onClick={openMain}>
          <Maximize2 />
        </Button>
      </header>

      <div className="relative flex min-h-0 flex-1 flex-col gap-1.5 overflow-hidden px-3 pb-2.5">
        <CloudCard />
        {showDownloads ? <DownloadsCard status={downloads} /> : null}
        <QuickLaunch rowCount={showDownloads ? 2 : 3} />
      </div>

      <footer className="relative grid shrink-0 grid-cols-[1fr_auto] gap-2 border-t border-hairline p-3">
        <Button variant="primary" onClick={openMain}>
          <AppWindow />
          Ana pencereyi aç
        </Button>
        <Button variant="ghost" onClick={quit}>
          <Power />
          Çıkış
        </Button>
      </footer>
      <WidgetNotices />
    </div>
  );
}

/** Live Cloud Save line: the job in flight, else the last sync. */
function CloudCard() {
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
        {PHASE_COPY[active.phase]}: {active.title}
        {active.progress !== null ? <span className="numeric">, {Math.round(active.progress * 100)}%</span> : null}
      </>
    );
  } else if (connected) {
    line = status?.lastSyncAt ? (
      `Son yedek ${formatAgo(status.lastSyncAt)}`
    ) : (
      "Google Drive bağlı, henüz yedek yok"
    );
  } else {
    line = status === null ? "…" : "Google Drive bağlı değil";
  }

  return (
    <WidgetCard>
      <IconTile>
        <CloudUpload />
      </IconTile>
      <div className="min-w-0 flex-1" aria-live="polite">
        <p className="text-[13px] font-medium text-foreground">Cloud Save</p>
        <p className={cn("mt-0.5 truncate text-[12px]", active ? "text-brand" : "text-muted-foreground")}>{line}</p>
      </div>
      {connected ? (
        <Button
          size="sm"
          className="h-7 gap-1.5 px-2.5 text-[12px]"
          title="Tüm oyunların kayıtlarını yedekle"
          aria-label="Tümünü yedekle"
          onClick={() => void runBackupAll()}
          disabled={uploading || active !== undefined}
        >
          {uploading ? <LoaderCircle className="animate-spin" aria-hidden /> : null}
          Yedekle
        </Button>
      ) : (
        <Button size="sm" className="h-7 px-2.5 text-[12px]" onClick={openMain}>
          Bağla
        </Button>
      )}
    </WidgetCard>
  );
}

/** Only while something is downloading or paused: count, the lead download, total speed, one-tap pause/resume. */
function DownloadsCard({ status }: { status: TorrentStatus }) {
  const { lead, active, paused, speed } = status;
  const [busy, setBusy] = useState(false);
  if (lead === null) return null;
  const ratio = lead.totalBytes > 0 ? Math.min(1, lead.progressBytes / lead.totalBytes) : 0;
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
        <Download />
      </IconTile>
      <div className="min-w-0 flex-1" aria-live="polite">
        <p className="flex items-baseline gap-2 text-[13px] font-medium text-foreground">
          İndirmeler
          <span className="numeric text-[12px] font-normal text-muted-foreground">
            {active > 0 ? `${active} aktif` : `${paused} duraklatıldı`}
          </span>
          {active > 0 ? (
            <span className="numeric ml-auto inline-flex items-center gap-0.5 text-[12px] font-normal text-muted-foreground tabular-nums" title="Toplam indirme hızı">
              <ArrowDown className="size-3" aria-hidden />
              {formatSpeed(speed)}
            </span>
          ) : null}
        </p>
        <p className="mt-0.5 truncate text-[12px] text-muted-foreground" title={lead.name}>
          {lead.name}
        </p>
        <div
          role="progressbar"
          aria-label={`${lead.name} ilerlemesi`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.floor(ratio * 100)}
          className="mt-1.5 h-1.5 overflow-hidden rounded-full bg-canvas ring-1 ring-inset ring-hairline"
        >
          <div className="h-full origin-left rounded-full bg-brand transition-transform duration-700 ease-out" style={{ transform: `scaleX(${ratio})` }} />
        </div>
        <button
          type="button"
          onClick={openDownloads}
          className="group mt-1.5 inline-flex items-center gap-1 rounded text-[12px] font-medium text-brand outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
        >
          İndirmeler'i aç
          <ArrowRight className="size-3 transition-transform group-hover:translate-x-0.5" aria-hidden />
        </button>
      </div>
      <Button
        size="icon"
        variant="secondary"
        disabled={busy}
        aria-label={pausing ? "Tüm indirmeleri duraklat" : "Tüm indirmeleri sürdür"}
        title={pausing ? "Duraklat" : "Sürdür"}
        onClick={() => void toggle()}
      >
        {pausing ? <Pause /> : <Play />}
      </Button>
    </WidgetCard>
  );
}

/** Running games first (live timer), then the last played / newest: three rows (two beside the downloads card). */
function QuickLaunch({ rowCount }: { rowCount: number }) {
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const live = games.filter((g) => g.id in running);
  const { games: recent, played } = featuredGames(
    games.filter((g) => !(g.id in running)),
    rowCount,
  );
  const rows = [...live, ...recent].slice(0, rowCount);

  return (
    <section aria-labelledby="quick-launch" className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border border-hairline bg-surface p-1">
      <h2 id="quick-launch" className="px-1.5 pt-0.5 pb-1 text-[12px] text-faint">
        {live.length > 0 || played ? "Son oynanan" : "Son eklenen"}
      </h2>
      {rows.length === 0 ? (
        <p className="px-1.5 pb-2 text-[13px] text-muted-foreground">Kütüphanede henüz oyun yok</p>
      ) : (
        <ul>
          {rows.map((game) => {
            const startedAt = running[game.id];
            return (
              <li key={game.id} className="flex items-center gap-3 rounded-lg px-1.5 py-1 hover:bg-elevated">
                <GameCover game={game} className="w-8 shrink-0 rounded-md border border-hairline" />
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[13px] font-medium text-foreground" title={game.title}>
                    {game.title}
                  </p>
                  <p className="truncate text-[12px] text-muted-foreground">
                    {startedAt !== undefined ? (
                      <span className="numeric text-brand-alt">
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
                  <Button size="icon" variant="primary" aria-label={`${game.title} oyna`} onClick={() => void launchGame(game)}>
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
  return <section className="flex shrink-0 items-center gap-3 rounded-xl border border-hairline bg-surface px-3 py-2.5">{children}</section>;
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
