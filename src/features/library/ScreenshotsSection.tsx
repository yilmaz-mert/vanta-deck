import { ChevronLeft, ChevronRight, FolderSearch, ImageOff, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { attemptDone, formatDate } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent } from "@/components/ui/dialog";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { dateFormat, getT, useT } from "@/i18n";
import { assetUrl, errorMessage, type Game, ipc, type Screenshot } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { SHOTS_PREVIEW, step } from "./game-extras";

const formatMoment = (unixSecs: number) =>
  dateFormat({ dateStyle: "medium", timeStyle: "short" }).format(new Date(unixSecs * 1000));

/** The last list per game, for this session: opened again, the section has its size at once. */
const lastShots = new Map<string, Screenshot[]>();

/** Looks again when the game closes: that is when new ones appear. */
function useScreenshots(gameId: string, title: string, running: boolean) {
  const [request, setRequest] = useState(0);
  const [shots, setShots] = useState<Screenshot[] | null>(() => lastShots.get(gameId) ?? null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    ipc.library
      .screenshots(gameId)
      .then((found) => {
        lastShots.set(gameId, found);
        if (cancelled) return;
        setShots(found);
        setError(null);
      })
      .catch((err: unknown) => !cancelled && setError(errorMessage(err)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
  }, [gameId, title, running, request]);

  return { shots, error, loading, refresh: () => setRequest((n) => n + 1) };
}

/** The game's screenshots from the folders Steam, NVIDIA, AMD and the Game Bar use. */
export function ScreenshotsSection({ game, running }: { game: Game; running: boolean }) {
  const t = useT().library.shots;
  const { shots, error, loading, refresh } = useScreenshots(game.id, game.title, running);
  // The arrows turn only for a search that lasts.
  const spinning = useSteady(loading);
  const [all, setAll] = useState(false);
  /** The id shown large: a new search may move its place in the list. */
  const [viewing, setViewing] = useState<string | null>(null);
  const found = shots ?? [];
  const shown = all ? found : found.slice(0, SHOTS_PREVIEW);
  const viewingIndex = found.findIndex((s) => s.id === viewing);

  const again = (
    <Button size="icon" variant="ghost" aria-label={t.refresh} title={t.refresh} disabled={loading} onClick={refresh}>
      <RefreshCw className={cn(spinning && "animate-spin")} aria-hidden />
    </Button>
  );

  if (found.length === 0) {
    return (
      <Panel className="col-span-12 flex-row items-center gap-2.5 px-5 py-2.5">
        <h2 className="shrink-0 text-[13px] font-medium text-foreground">{t.title}</h2>
        <p role="status" className="min-w-0 flex-1 truncate text-[12px] text-faint">
          {error ?? (shots === null ? t.searching : t.none)}
        </p>
        {again}
      </Panel>
    );
  }

  return (
    <Panel className="col-span-12">
      <PanelHeader
        title={t.title}
        aside={
          <>
            <span className="tabular-nums mr-2 text-[12px] text-faint">{found.length}</span>
            {again}
          </>
        }
      />
      <div className="px-5 pt-2 pb-5">
        <ul className="grid grid-cols-2 gap-3 @3xl:grid-cols-3 @5xl:grid-cols-4">
          {shown.map((shot) => (
            <ShotCard key={shot.id} gameId={game.id} shot={shot} onOpen={() => setViewing(shot.id)} />
          ))}
        </ul>
        {found.length > shown.length ? (
          <Button size="sm" variant="ghost" className="mt-3 -ml-2.5" onClick={() => setAll(true)}>
            {t.showAll(found.length)}
          </Button>
        ) : null}
      </div>
      {viewingIndex >= 0 ? (
        <ShotViewer
          gameId={game.id}
          title={game.title}
          shots={found}
          index={viewingIndex}
          onMove={(index) => setViewing(found[index]?.id ?? null)}
          onClose={() => setViewing(null)}
        />
      ) : null}
    </Panel>
  );
}

/** The local copy `prepare` makes; `undefined` = being made, `null` = failed. */
function usePrepared(
  known: string | null,
  gameId: string,
  shotId: string,
  prepare: (gameId: string, shotId: string) => Promise<string>,
): string | null | undefined {
  const [made, setMade] = useState<string | null | undefined>(undefined);
  useEffect(() => {
    if (known !== null) return;
    let cancelled = false;
    prepare(gameId, shotId)
      .then((path) => !cancelled && setMade(path))
      .catch(() => !cancelled && setMade(null));
    return () => {
      cancelled = true;
    };
  }, [known, gameId, shotId, prepare]);
  return known ?? made;
}

function ShotCard({ gameId, shot, onOpen }: { gameId: string; shot: Screenshot; onOpen: () => void }) {
  const t = useT().library.shots;
  const path = usePrepared(shot.thumbPath, gameId, shot.id, ipc.library.screenshotThumb);
  const [broken, setBroken] = useState(false);
  const src = path && !broken ? assetUrl(path) : null;
  const source = t.sources[shot.source];
  return (
    <li className="min-w-0">
      <button
        type="button"
        onClick={onOpen}
        aria-label={t.enlarge(source, formatMoment(shot.takenAt))}
        title={shot.fileName}
        className="relative grid aspect-video w-full cursor-zoom-in place-items-center overflow-hidden rounded-lg border border-hairline bg-elevated outline-none hover:border-hairline-strong focus-visible:ring-2 focus-visible:ring-ring"
      >
        {src ? (
          <img
            src={src}
            alt=""
            width={480}
            height={270}
            loading="lazy"
            decoding="async"
            draggable={false}
            onError={() => setBroken(true)}
            className="absolute inset-0 size-full object-cover"
          />
        ) : path === undefined ? (
          <span aria-hidden className="absolute inset-0 animate-pulse bg-elevated-hover" />
        ) : (
          <ImageOff className="size-5 text-faint" aria-hidden />
        )}
        <span className="absolute top-2 left-2 rounded-md bg-black/70 px-1.5 py-0.5 text-[11px] font-medium text-white">
          {source}
        </span>
      </button>
      <p className="tabular-nums mt-1.5 truncate text-[12px] text-faint">{formatDate(shot.takenAt)}</p>
    </li>
  );
}

function ShotViewer({
  gameId,
  title,
  shots,
  index,
  onMove,
  onClose,
}: {
  gameId: string;
  title: string;
  shots: readonly Screenshot[];
  index: number;
  onMove: (index: number) => void;
  onClose: () => void;
}) {
  const t = useT().library;
  const count = shots.length;
  const shot = shots[index];

  useEffect(() => {
    if (count < 2) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      onMove(step(index, e.key === "ArrowLeft" ? -1 : 1, count));
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [count, index, onMove]);

  if (!shot) return null;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        title={title}
        description={
          <span className="flex flex-wrap gap-x-3">
            <span>{t.shots.sources[shot.source]}</span>
            <span className="tabular-nums">{formatMoment(shot.takenAt)}</span>
            {count > 1 ? <span className="tabular-nums">{t.media.counter(index + 1, count)}</span> : null}
          </span>
        }
        className="h-[calc(100vh-48px)] max-h-none w-[calc(100vw-48px)]"
      >
        <DialogBody className="flex flex-col gap-3 overflow-hidden">
          <LargeShot key={shot.id} gameId={gameId} shot={shot} />
          <div className="flex shrink-0 items-center justify-center gap-2">
            {count > 1 ? (
              <Button size="icon" variant="ghost" aria-label={t.media.previous} onClick={() => onMove(step(index, -1, count))}>
                <ChevronLeft />
              </Button>
            ) : null}
            <Button
              size="sm"
              onClick={() => void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.library.revealScreenshot(gameId, shot.id))}
            >
              <FolderSearch aria-hidden />
              {t.shots.reveal}
            </Button>
            {count > 1 ? (
              <Button size="icon" variant="ghost" aria-label={t.media.next} onClick={() => onMove(step(index, 1, count))}>
                <ChevronRight />
              </Button>
            ) : null}
          </div>
        </DialogBody>
      </DialogContent>
    </Dialog>
  );
}

/** The small copy stands in until the large one is made. */
function LargeShot({ gameId, shot }: { gameId: string; shot: Screenshot }) {
  const t = useT().library.shots;
  const path = usePrepared(null, gameId, shot.id, ipc.library.screenshotPreview);
  const src = assetUrl(path ?? shot.thumbPath);
  return (
    <div className="relative grid min-h-0 flex-1 place-items-center overflow-hidden rounded-lg bg-canvas">
      {path === null ? (
        <p role="alert" className="text-[13px] text-muted-foreground">
          {t.unreadable}
        </p>
      ) : (
        <>
          {src ? (
            <img src={src} alt={shot.fileName} draggable={false} className="absolute inset-0 size-full object-contain" />
          ) : null}
          {path === undefined ? (
            <span className="absolute right-3 bottom-3">
              <VantaLoader />
            </span>
          ) : null}
        </>
      )}
    </div>
  );
}
