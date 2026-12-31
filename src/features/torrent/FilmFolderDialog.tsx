import { CircleAlert, FolderInput, Info } from "lucide-react";
import { cancelFilm, leaveFilm, takeFilm, useFilmMove } from "@/app/film-move";
import { formatSize } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Fact, MoveProgress } from "@/components/game/MoveProgress";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { formatCount, useT } from "@/i18n";
import { missingSpace } from "@/lib/folder-move";
import type { FilmFolder } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { driveOf } from "./space-check";

/** The question before a folder goes into the film folder, then the move. Closing it does not stop a running one. */
export function FilmFolderDialog() {
  const t = useT();
  const film = useFilmMove((s) => (s.open ? s.film : null));
  const moving = useFilmMove((s) => s.moving);
  return (
    <Dialog open={film !== null} onOpenChange={(open) => (open ? undefined : leaveFilm())}>
      {film ? (
        <DialogContent title={moving ? t.library.move.movingTitle(film.name) : t.torrent.filmMove.title} description={moving ? t.library.move.background : t.torrent.filmMove.intro}>
          <Flow film={film} moving={moving} />
        </DialogContent>
      ) : null}
    </Dialog>
  );
}

function Flow({ film, moving }: { film: FilmFolder; moving: boolean }) {
  const t = useT();
  const f = t.torrent.filmMove;
  const progress = useFilmMove((s) => s.progress);
  const cancelling = useFilmMove((s) => s.cancelling);
  const failure = useFilmMove((s) => s.failure);
  // A copy has something to show; a move on the same drive is over before that.
  if (moving && progress !== null) return <MoveProgress progress={progress} cancelling={cancelling} onCancel={() => void cancelFilm()} />;

  const drive = driveOf(film.source);
  const sameDrive = drive !== null && drive === driveOf(film.target);
  const needed = sameDrive ? null : missingSpace(film.bytes, film.freeBytes);
  return (
    <>
      {/* As tall as the move that follows, with room for a reason of two lines. */}
      <DialogBody className="space-y-3">
        <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-6 gap-y-3 rounded-xl border border-card-border px-4 py-3">
          <Fact term={t.torrent.ready.from}>
            <Path path={film.source} />
          </Fact>
          <Fact term={t.torrent.ready.size} className="text-right">
            {formatSize(film.bytes)}
          </Fact>
          <Fact term={f.to}>
            <Path path={film.target} />
          </Fact>
          <Fact term={t.library.move.files} count className="text-right">
            {formatCount(film.files)}
          </Fact>
        </dl>
        <p role={failure ? "alert" : undefined} className={cn("flex min-h-10 items-start gap-2 text-[12px] leading-relaxed tabular-nums", failure && !failure.cancelled ? "text-destructive" : needed !== null ? "text-warning" : "text-muted-foreground")}>
          {(failure && !failure.cancelled) || needed !== null ? <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden /> : <Info className="mt-px size-3.5 shrink-0 text-faint" aria-hidden />}
          {failure ? failure.message : needed !== null ? t.library.move.tight(formatSize(needed)) : sameDrive ? t.torrent.ready.sameDrive : t.torrent.ready.otherDrive}
        </p>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button variant="ghost" onClick={leaveFilm} disabled={moving}>
          {t.common.cancel}
        </Button>
        <Button variant="primary" onClick={() => void takeFilm()} disabled={moving || needed !== null}>
          {moving ? <VantaLoader size={16} tone="mono" /> : <FolderInput />}
          {f.move}
        </Button>
      </DialogFooter>
    </>
  );
}

function Path({ path }: { path: string }) {
  return (
    <span className="block truncate select-text" title={path}>
      {path}
    </span>
  );
}
