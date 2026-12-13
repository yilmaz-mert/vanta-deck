import { AppWindow, CloudUpload, Cpu, Gamepad2, Maximize2, Play, Power } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { ensureCloudStatus, formatAgo, isActivePhase, PHASE_COPY, useCloud } from "@/app/cloud";
import { describeGlobalShortcut, ensureCoreStatus, useCoreStatus, PALETTE_GLOBAL_KEYS } from "@/app/core-status";
import { ensureLibrary, featuredGames, formatLastPlayed, formatPlaytime, launchGame, useLibrary } from "@/app/library";
import { useNotices } from "@/app/notices";
import { GameCover } from "@/components/game/GameCover";
import { SessionClock } from "@/components/game/SessionClock";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { NoticeStack } from "@/components/ui/notice-stack";
import { LogoMark } from "@/components/brand/LogoMark";
import { Button } from "@/components/ui/button";
import { KeyCombo } from "@/components/ui/kbd";
import { StatusDot } from "@/components/ui/status-dot";
import { ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const CORE_MODULES = ["Uygulama kabuğu", "Komut paleti", "Sistem tepsisi", "Oyun kütüphanesi", "Cloud Save"] as const;

function openMain() {
  ipc.showMainWindow().catch((err: unknown) => console.error("show main failed", err));
}

function quit() {
  ipc.quitApp().catch((err: unknown) => console.error("quit failed", err));
}

/** 360×440 Windows 11–style flyout. Fixed layout: never scrolls. Hides on blur (Rust) or Esc. */
export function TrayWidget() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const shortcut = describeGlobalShortcut(snapshot);
  const running = snapshot.state === "ready";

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

      <div className="relative flex min-h-0 flex-1 flex-col gap-2 px-3 pb-3">
        <CloudCard />

        <GameCard />

        <WidgetCard className="flex-col items-stretch gap-3">
          <div className="flex items-center gap-3">
            <IconTile>
              <Cpu />
            </IconTile>
            <p className="flex-1 text-[13px] font-medium text-foreground">Çekirdek modüller</p>
            <span className="text-[12px] text-muted-foreground">
              <span className="numeric text-foreground">{CORE_MODULES.length}</span> etkin
            </span>
          </div>
          <ul className="flex flex-wrap gap-1.5">
            {CORE_MODULES.map((name) => (
              <li key={name} className="rounded-md border border-hairline bg-elevated px-2 py-0.5 text-[12px] text-muted-foreground">
                {name}
              </li>
            ))}
          </ul>
          <div className="flex items-center justify-between border-t border-hairline pt-2.5 text-[12px] text-muted-foreground">
            <span className="flex items-center gap-1.5">
              <StatusDot tone={shortcut.tone} />
              Global kısayol, {shortcut.label.toLocaleLowerCase("tr")}
            </span>
            <KeyCombo keys={PALETTE_GLOBAL_KEYS} />
          </div>
        </WidgetCard>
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
      <>
        Son yedek <span className="numeric">{formatAgo(status.lastSyncAt)}</span>
      </>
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
      {active ? (
        <span aria-hidden className="live-dot size-1.5 shrink-0 rounded-full bg-brand" />
      ) : (
        <StatusDot tone={connected ? "ok" : "idle"} />
      )}
    </WidgetCard>
  );
}

/** The running game (live), else the last played one, ready to launch. */
function GameCard() {
  const games = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const runningId = Object.keys(running)[0];
  const game =
    (runningId ? games.find((g) => g.id === runningId) : undefined) ?? featuredGames(games, 1).games[0];

  if (!game) {
    return (
      <WidgetCard>
        <div aria-hidden className="grid h-[52px] w-9 shrink-0 place-items-center rounded-md border border-dashed border-hairline-strong">
          <Gamepad2 className="size-4 text-faint" strokeWidth={1.75} />
        </div>
        <div className="min-w-0 flex-1">
          <p className="text-[12px] text-faint">Son oynanan</p>
          <p className="mt-0.5 text-[13px] text-muted-foreground">Kütüphanede henüz oyun yok</p>
        </div>
      </WidgetCard>
    );
  }

  const startedAt = running[game.id];
  const playtime = formatPlaytime(game.totalPlaytimeSecs);
  return (
    <WidgetCard>
      <GameCover game={game} className="w-9 shrink-0 rounded-md border border-hairline" />
      <div className="min-w-0 flex-1">
        <p className="text-[12px] text-faint">{startedAt !== undefined ? "Şu an" : game.lastPlayedAt ? "Son oynanan" : "Son eklenen"}</p>
        <p className="mt-0.5 truncate text-[13px] font-medium text-foreground">{game.title}</p>
        <p className="mt-0.5 truncate text-[12px] text-muted-foreground">
          {startedAt !== undefined ? (
            <span className="numeric">
              <SessionClock startedAt={startedAt} />
            </span>
          ) : (
            <>
              <span className="numeric">{formatLastPlayed(game.lastPlayedAt)}</span>
              {playtime ? <span className="numeric">, {playtime}</span> : null}
            </>
          )}
        </p>
      </div>
      {startedAt !== undefined ? (
        <PlayingBadge />
      ) : (
        <Button size="sm" variant="primary" aria-label={`${game.title} oyna`} onClick={() => void launchGame(game)}>
          <Play fill="currentColor" />
          Oyna
        </Button>
      )}
    </WidgetCard>
  );
}


function WidgetNotices() {
  const notices = useNotices((s) => s.notices);
  const dismiss = useNotices((s) => s.dismiss);
  return <NoticeStack notices={notices} onDismiss={dismiss} className="right-3 bottom-[72px] w-[calc(100vw-24px)]" />;
}

function WidgetCard({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <section className={cn("flex items-center gap-3 rounded-xl border border-hairline bg-surface p-3", className)}>{children}</section>
  );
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
