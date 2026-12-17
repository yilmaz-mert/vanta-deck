import { ArrowLeft, Ban, FolderOpen, HardDrive, Pencil, Play, Star, Trash2 } from "lucide-react";
import { type CSSProperties, lazy, type ReactNode, Suspense, useState } from "react";
import {
  attempt,
  attemptDone,
  formatDate,
  mutateGame,
  formatLastPlayed,
  formatPlaytime,
  launchGame,
  useLibrary,
} from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { SessionClock } from "@/components/game/SessionClock";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { GameCloudSection } from "@/features/cloud-save";
import { getT, useT } from "@/i18n";
import { assetUrl, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

import { LaunchNotesPanel } from "./LaunchNotesPanel";
import { MoveGameRow } from "./MoveGameButton";
import { PatchNotesSection } from "./PatchNotesSection";
import { ScreenshotsSection } from "./ScreenshotsSection";
import { TechStrip } from "./TechStrip";
import { UninstallRow } from "./UninstallButton";

const EditGameDialog = lazy(() => import("./EditGameDialog").then((m) => ({ default: m.EditGameDialog })));

const HEX = /^#[0-9a-f]{6}$/i;

/** Buttons that shrink to their icon where the action row is short; the running badge takes more of it than Play. */
const LABELLED = {
  idle: { button: "@max-2xl:w-9 @max-2xl:px-0", text: "@max-2xl:hidden" },
  running: { button: "@max-4xl:w-9 @max-4xl:px-0", text: "@max-4xl:hidden" },
} as const;

export function GameDetailView({ id }: { id: string }) {
  const t = useT().library;
  const d = t.detail;
  const game = useLibrary((s) => s.games.find((g) => g.id === id));
  const load = useLibrary((s) => s.load);
  const startedAt = useLibrary((s) => s.running[id]);
  const closeGame = useUiStore((s) => s.closeGame);
  const [editing, setEditing] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);

  if (!game) {
    return load === "loading" ? null : (
      <EmptyState icon={HardDrive} title={d.notFound} description={d.notFoundBody}>
        <Button className="mt-5" onClick={closeGame}>
          <ArrowLeft />
          {d.backToLibrary}
        </Button>
      </EmptyState>
    );
  }

  const labelled = LABELLED[startedAt === undefined ? "idle" : "running"];
  const accentStyle: CSSProperties & { "--game-accent"?: string } =
    game.accentColor && HEX.test(game.accentColor) ? { "--game-accent": game.accentColor } : {};

  return (
    <div style={accentStyle} className="relative isolate">
      {accentStyle["--game-accent"] ? <div aria-hidden className="game-ambient pointer-events-none absolute -inset-x-8 -top-8 -z-10 h-[520px]" /> : null}
      <button
        type="button"
        onClick={closeGame}
        className="-ml-2 mb-4 inline-flex h-8 items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-elevated hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ArrowLeft className="size-4" aria-hidden />
        {d.library}
      </button>

      <Hero game={game} />

      <div className="relative -mt-16 flex flex-wrap items-end gap-x-6 gap-y-4 px-6">
        <GameCover
          game={game}
          eager
          className="w-[128px] shrink-0 rounded-[12px] border border-hairline-strong shadow-2xl shadow-black/60"
        />
        <div className="flex min-w-0 flex-1 flex-col gap-4 pb-1">
          <Title game={game} />
          <div className="flex flex-wrap items-center gap-2">
            <PlayControl game={game} startedAt={startedAt} />
            {/* One group: should it ever not fit beside Play, it moves as a whole. */}
            <div className="flex items-center gap-2">
              <Button
                className={labelled.button}
                aria-label={d.openFolder}
                title={d.openFolder}
                onClick={() => void attemptDone(t.notices.folderOpenFailed, () => ipc.library.openFolder(game.id))}
              >
                <FolderOpen />
                <span className={labelled.text}>{d.openFolder}</span>
              </Button>
              <Button className={labelled.button} aria-label={d.edit} title={d.edit} onClick={() => setEditing(true)}>
                <Pencil />
                <span className={labelled.text}>{d.edit}</span>
              </Button>
              <FavoriteButton game={game} />
              <Button
                variant="ghost"
                size="icon"
                aria-label={d.remove}
                title={d.remove}
                onClick={() => setConfirmRemove(true)}
                className="hover:text-destructive"
              >
                <Trash2 />
              </Button>
            </div>
          </div>
        </div>
      </div>

      <div className="mt-8 grid grid-cols-12 gap-3">
        <TechStrip key={`tech-${game.id}`} game={game} />

        {/* An excluded game has only a status strip for Cloud Save: playtime takes the row. */}
        <Panel className="col-span-12 @3xl:col-span-7 [:has(>[data-cloud-ignored])>&]:col-span-12">
          <PanelHeader title={d.playSection} />
          <dl className="grid grid-cols-2 gap-x-8 gap-y-5 px-5 pt-3 pb-5">
            <Stat term={d.totalTime} large>
              {formatPlaytime(game.totalPlaytimeSecs) ?? <span className="font-sans text-muted-foreground">{d.notYet}</span>}
            </Stat>
            <Stat term={d.lastPlayed} large>
              {startedAt !== undefined ? (
                <span className="font-sans text-brand">{d.now}</span>
              ) : (
                <span className={game.lastPlayedAt === null ? "font-sans text-muted-foreground" : undefined}>
                  {formatLastPlayed(game.lastPlayedAt)}
                </span>
              )}
            </Stat>
            <Stat term={d.added}>{formatDate(game.addedAt)}</Stat>
            <Stat term={d.thisSession}>
              {startedAt !== undefined ? <SessionClock startedAt={startedAt} /> : <span className="text-faint">—</span>}
            </Stat>
          </dl>
        </Panel>

        <GameCloudSection gameId={game.id} running={startedAt !== undefined} />

        <Panel className="col-span-12">
          <PanelHeader title={d.install} />
          <dl className="grid gap-4 px-5 pt-3 pb-5 @3xl:grid-cols-2">
            <PathStat term={d.exe} value={game.exePath} />
            <PathStat term={d.folder} value={game.installDir} />
          </dl>
          <RunAsAdminRow game={game} />
          <MoveGameRow key={`move-${game.id}`} game={game} />
          <UninstallRow game={game} />
        </Panel>

        <LaunchNotesPanel key={`launch-${game.id}`} game={game} />
        <ScreenshotsSection key={`shots-${game.id}`} game={game} running={startedAt !== undefined} />
        <PatchNotesSection key={game.id} gameId={game.id} title={game.title} />
      </div>

      <Suspense fallback={null}>{editing ? <EditGameDialog game={game} onClose={() => setEditing(false)} /> : null}</Suspense>
      <RemoveDialog game={game} open={confirmRemove} onOpenChange={setConfirmRemove} />
    </div>
  );
}

function Hero({ game }: { game: Game }) {
  const hero = assetUrl(game.heroPath);
  return (
    <div className="relative h-[260px] overflow-hidden rounded-[18px] @5xl:h-[320px] @7xl:h-[380px] border border-hairline bg-surface">
      {hero ? (
        <img src={hero} alt="" width={1920} height={620} decoding="async" draggable={false} className="absolute inset-0 size-full object-cover" />
      ) : (
        <>
          <div
            aria-hidden
            className="absolute inset-0 [background-image:radial-gradient(var(--hairline-strong)_1px,transparent_1px)] [background-size:18px_18px] [mask-image:linear-gradient(to_bottom,black,transparent_85%)]"
          />
          <div aria-hidden className="game-glow absolute inset-0" />
        </>
      )}
      <div aria-hidden className="absolute inset-0 bg-gradient-to-t from-canvas via-canvas/30 to-transparent" />
    </div>
  );
}

function Title({ game }: { game: Game }) {
  const logo = assetUrl(game.logoPath);
  return logo ? (
    <>
      <h1 className="sr-only">{game.title}</h1>
      <img
        src={logo}
        alt=""
        decoding="async"
        draggable={false}
        className="max-h-[84px] max-w-[min(420px,100%)] self-start object-contain object-left drop-shadow-[0_4px_24px_rgb(0_0_0/0.6)]"
      />
    </>
  ) : (
    <h1 className="text-[28px] leading-[1.05] font-semibold tracking-[-0.03em] text-balance text-foreground">{game.title}</h1>
  );
}

function PlayControl({ game, startedAt }: { game: Game; startedAt: number | undefined }) {
  const t = useT().library;
  const [starting, setStarting] = useState(false);
  if (startedAt !== undefined) {
    return (
      <PlayingBadge size="lg">
        <span className="numeric text-muted-foreground">
          <SessionClock startedAt={startedAt} />
        </span>
      </PlayingBadge>
    );
  }
  return (
    <Button
      variant="primary"
      className="h-10 px-5"
      disabled={starting}
      onClick={() => {
        setStarting(true);
        void launchGame(game).finally(() => setStarting(false));
      }}
    >
      {starting ? <VantaLoader tone="mono" /> : <Play className="fill-primary-foreground stroke-primary-foreground" aria-hidden />}
      {t.play}
    </Button>
  );
}

function FavoriteButton({ game }: { game: Game }) {
  const t = useT().library;
  return (
    <Button
      size="icon"
      aria-pressed={game.isFavorite}
      aria-label={game.isFavorite ? t.favoriteRemove : t.favoriteAdd}
      title={game.isFavorite ? t.favoriteRemove : t.favoriteAdd}
      className={cn("size-9", game.isFavorite && "text-brand")}
      onClick={() => void mutateGame(t.notices.favoriteFailed, () => ipc.library.setFavorite(game.id, !game.isFavorite))}
    >
      <Star fill={game.isFavorite ? "currentColor" : "none"} aria-hidden />
    </Button>
  );
}

/**
 * "Yönetici olarak başlat": the game starts through Windows' own UAC prompt.
 * Games whose exe demands it are elevated anyway; this skips the failed try.
 */
function RunAsAdminRow({ game }: { game: Game }) {
  const d = useT().library.detail;
  const [saving, setSaving] = useState(false);
  const viaSteam = game.launchViaSteam && game.steamAppId !== null;
  const toggle = async (enabled: boolean) => {
    setSaving(true);
    await mutateGame(getT().library.notices.settingFailed, () => ipc.library.setRunAsAdmin(game.id, enabled));
    setSaving(false);
  };
  return (
    <div className="flex items-start gap-6 border-t border-hairline px-5 py-4">
      <div className="min-w-0 flex-1">
        <p id="run-as-admin-title" className="text-[13px] font-medium text-foreground">
          {d.runAsAdmin}
        </p>
        <p id="run-as-admin-desc" className="mt-0.5 max-w-[72ch] text-[12px] leading-relaxed text-faint">
          {d.runAsAdminHint}
          {viaSteam ? d.runAsAdminSteam : null}
        </p>
      </div>
      <Switch
        checked={game.runAsAdmin}
        disabled={saving}
        onCheckedChange={(enabled) => void toggle(enabled)}
        aria-labelledby="run-as-admin-title"
        aria-describedby="run-as-admin-desc"
      />
    </div>
  );
}

function Stat({ term, large = false, children }: { term: string; large?: boolean; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className={cn("numeric mt-1 truncate text-foreground", large ? "text-[20px] tracking-[-0.02em]" : "text-[13px]")}>
        {children}
      </dd>
    </div>
  );
}

function PathStat({ term, value }: { term: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[12px] text-foreground select-text" title={value}>
        {value}
      </dd>
    </div>
  );
}

function RemoveDialog({ game, open, onOpenChange }: { game: Game; open: boolean; onOpenChange: (open: boolean) => void }) {
  const t = useT();
  const d = t.library.detail;
  const [working, setWorking] = useState<"remove" | "ignore" | null>(null);
  const removing = working !== null;

  const leave = () => {
    onOpenChange(false);
    useUiStore.getState().closeGame();
  };
  const remove = async () => {
    setWorking("remove");
    const done = await attemptDone(getT().library.detail.removeFailed, () => ipc.library.remove(game.id));
    setWorking(null);
    if (!done) return;
    leave();
    notify({ tone: "success", title: getT().library.detail.removed(game.title) });
  };
  /** Forgets the entry and keeps its folder out of later scans. */
  const ignore = async () => {
    setWorking("ignore");
    const left = await attempt(getT().library.ignore.failed, () => ipc.library.ignoreGame(game.id));
    setWorking(null);
    if (!left) return;
    leave();
    notify({ tone: "info", title: getT().library.ignore.done(game.title), message: getT().library.ignore.undoHint });
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !removing && onOpenChange(next)}>
      <DialogContent
        size="sm"
        title={d.removeTitle(game.title)}
        description={d.removeBody}
      >
        <DialogBody className="pb-1">
          <p className="numeric truncate rounded-lg border border-hairline bg-canvas px-3 py-2 text-[12px] text-muted-foreground" title={game.installDir}>
            {game.installDir}
          </p>
          <p className="mt-3 text-[12px] leading-relaxed text-faint">{d.removeHint}</p>
          <p className="mt-2 text-[12px] leading-relaxed text-faint">{t.library.ignore.dialogHint}</p>
        </DialogBody>
        <DialogFooter className="justify-end">
          <Button variant="ghost" className="mr-auto" disabled={removing} onClick={() => void ignore()}>
            {working === "ignore" ? <VantaLoader tone="mono" /> : <Ban />}
            {t.library.ignore.action}
          </Button>
          <Button onClick={() => onOpenChange(false)} disabled={removing}>
            {t.common.cancel}
          </Button>
          <Button
            variant="danger"
            disabled={removing}
            onClick={() => void remove()}
          >
            {working === "remove" ? <VantaLoader tone="mono" /> : <Trash2 />}
            {d.remove}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
